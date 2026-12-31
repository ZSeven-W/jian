//! MIT-SHM 1.2 transport for local software displays. Keep a complete image
//! in a private anonymous file. The X server maps it read-only. FileExt
//! allows bounded writes without exposing mapped bytes as Rust references.
use jian_render::{
    renderer::{PixmapFrames, PixmapUpdate},
    RenderScene, SceneOp,
};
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
pub(super) struct Transfer {
    active: Option<Buffer>,
    spare: Option<Buffer>,
    disabled: bool,
    spare_failed: bool,
}

pub(super) struct Buffer {
    file: File,
    segment: u32,
    width: u16,
    height: u16,
    scene: Option<RenderScene>,
}

impl Transfer {
    pub fn name(&self) -> &'static str {
        if self.active.is_some() {
            "shm"
        } else {
            "socket"
        }
    }
    fn clear(&mut self, conn: &RustConnection) {
        for b in [self.active.take(), self.spare.take()]
            .into_iter()
            .flatten()
        {
            if let Ok(cookie) = conn.shm_detach(b.segment) {
                cookie.ignore_error();
            }
        }
    }
    pub fn disable(&mut self, conn: &RustConnection) {
        self.clear(conn);
        self.disabled = true;
    }

    // Only successful, bounded raster scenes are eligible. Compare actual
    // drawing commands and glyph data, never view IDs or input events.
    pub fn remember(&mut self, scene: RenderScene) {
        let Some(active) = &mut self.active else {
            return;
        };
        let eligible = usize::from(active.width) * usize::from(active.height) <= 2_097_152
            && scene.ops.len() <= 4096
            && scene
                .ops
                .iter()
                .filter_map(|op| match op {
                    SceneOp::AtlasSprite(s) => s.upload.as_ref().map(|u| u.pixels.len()),
                    _ => None,
                })
                .sum::<usize>()
                <= 1_048_576;
        active.scene = eligible.then_some(scene);
    }

    pub fn reuse(
        &mut self,
        size: (u32, u32),
        scene: &RenderScene,
        raster: &mut PixmapFrames,
    ) -> Option<&Buffer> {
        let matches = |b: &Buffer| {
            (u32::from(b.width), u32::from(b.height)) == size
                && b.scene
                    .as_ref()
                    .is_some_and(|s| s.clear_color == scene.clear_color && s.ops == scene.ops)
        };
        if !self.active.as_ref().is_some_and(matches) {
            if !self.spare.as_ref().is_some_and(matches) || !raster.swap_previous_full() {
                return None;
            }
            std::mem::swap(&mut self.active, &mut self.spare);
        }
        self.active.as_ref()
    }

    pub fn buffer(
        &mut self,
        conn: &RustConnection,
        width: u16,
        height: u16,
        update: &PixmapUpdate<'_>,
    ) -> Option<&Buffer> {
        if self.disabled {
            return None;
        }
        if self
            .active
            .as_ref()
            .is_some_and(|b| (b.width, b.height) != (width, height))
        {
            self.clear(conn);
            self.spare_failed = false;
        }
        if self.active.is_none() {
            self.active = Buffer::create(conn, width, height);
            self.disabled = self.active.is_none();
        } else if update.width == width
            && update.height == height
            && !self.spare_failed
            && self.active.as_ref().is_some_and(|b| b.scene.is_some())
        {
            if self.spare.is_none() {
                self.spare = Buffer::create(conn, width, height);
                self.spare_failed = self.spare.is_none();
            }
            if self.spare.is_some() {
                std::mem::swap(&mut self.active, &mut self.spare);
            }
        } else if let Some(spare) = &mut self.spare {
            spare.scene = None;
        }
        self.active.as_ref()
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
            scene: None,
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
            scene: None,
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
