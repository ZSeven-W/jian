//! MIT-SHM 1.2 transport for local software displays. Keep a complete image
//! in a private anonymous file. The X server maps it read-only. FileExt
//! allows bounded writes without exposing mapped bytes as Rust references.
use jian_render::renderer::PixmapUpdate;
use rustix::fs::{memfd_create, MemfdFlags};
use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use x11rb::{
    connection::Connection,
    protocol::{shm::ConnectionExt, xproto::ImageFormat},
    rust_connection::RustConnection,
};

#[derive(Default)]
pub(super) enum Transfer {
    #[default]
    Probe,
    Active(Buffer),
    Socket,
}

pub(super) struct Buffer {
    file: File,
    segment: u32,
    width: u16,
    height: u16,
}

impl Transfer {
    pub fn name(&self) -> &'static str {
        if matches!(self, Self::Active(_)) {
            "shm"
        } else {
            "socket"
        }
    }

    pub fn disable(&mut self, conn: &RustConnection) {
        if let Self::Active(buffer) = self {
            if let Ok(cookie) = conn.shm_detach(buffer.segment) {
                cookie.ignore_error();
            }
        }
        *self = Self::Socket;
    }

    pub fn buffer(&mut self, conn: &RustConnection, width: u16, height: u16) -> Option<&Buffer> {
        if matches!(self, Self::Socket) {
            return None;
        }
        if matches!(self,Self::Active(buffer) if (buffer.width,buffer.height)!=(width,height)) {
            self.disable(conn);
            *self = Self::Probe;
        }
        if matches!(self, Self::Probe) {
            *self = Buffer::create(conn, width, height).map_or(Self::Socket, Self::Active);
        }
        if let Self::Active(buffer) = self {
            Some(buffer)
        } else {
            None
        }
    }
}

impl Buffer {
    fn create(conn: &RustConnection, width: u16, height: u16) -> Option<Self> {
        let version = conn.shm_query_version().ok()?.reply().ok()?;
        if (version.major_version, version.minor_version) < (1, 2) {
            return None;
        }
        let file = File::from(memfd_create("jian-x11-frame", MemfdFlags::CLOEXEC).ok()?);
        file.set_len(u64::from(width) * u64::from(height) * 4)
            .ok()?;
        let segment = conn.generate_id().ok()?;
        let fd = file.as_fd().try_clone_to_owned().ok()?;
        conn.shm_attach_fd(segment, fd, true).ok()?.check().ok()?;
        Some(Self {
            file,
            segment,
            width,
            height,
        })
    }

    pub fn write(&self, update: &PixmapUpdate<'_>) -> std::io::Result<()> {
        if update.bytes.is_empty() {
            return Ok(());
        }
        let pitch = u64::from(self.width) * 4;
        let offset = u64::from(update.y) * pitch + u64::from(update.x) * 4;
        if update.width == self.width {
            return self.file.write_all_at(update.bytes, offset);
        }
        for (row, data) in update
            .bytes
            .chunks_exact(usize::from(update.width) * 4)
            .enumerate()
        {
            self.file.write_all_at(data, offset + row as u64 * pitch)?;
        }
        Ok(())
    }

    pub fn present(&self, conn: &RustConnection, window: u32, gc: u32, depth: u8) -> bool {
        // One checked blit, including for expose events. The round trip is
        // also the fence: never overwrite the file while X is reading it.
        conn.shm_put_image(
            window,
            gc,
            self.width,
            self.height,
            0,
            0,
            self.width,
            self.height,
            0,
            0,
            depth,
            ImageFormat::Z_PIXMAP.into(),
            false,
            self.segment,
            0,
        )
        .is_ok_and(|cookie| cookie.check().is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    #[test]
    fn dirty_rows_keep_the_full_surface_stride() {
        let mut b = Buffer {
            file: File::from(memfd_create("jian-test", MemfdFlags::CLOEXEC).unwrap()),
            segment: 0,
            width: 4,
            height: 3,
        };
        b.write(&PixmapUpdate {
            x: 0,
            y: 0,
            width: 4,
            height: 3,
            bytes: &[1; 48],
        })
        .unwrap();
        b.write(&PixmapUpdate {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
            bytes: &[7; 16],
        })
        .unwrap();
        let mut bytes = Vec::new();
        b.file.read_to_end(&mut bytes).unwrap();
        let mut expected = [1; 48];
        expected[20..28].fill(7);
        expected[36..44].fill(7);
        assert_eq!(bytes, expected);
    }
}
