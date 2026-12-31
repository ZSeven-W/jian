//! Passive XDamage + MIT-SHM observer. It never generates input and accepts
//! only the hosted grid owned by the CI controller's child on private Xvfb.
#[cfg(all(target_os = "linux", not(target_env = "ohos"), feature = "desktop"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rustix::fs::{memfd_create, MemfdFlags};
    use std::{
        fs::File,
        io::{self, Write},
        os::{fd::AsFd, unix::fs::FileExt},
    };
    use x11rb::{
        connection::Connection,
        protocol::{
            damage::{ConnectionExt as _, ReportLevel},
            shm::ConnectionExt as _,
            xproto::{AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, MapState},
            Event,
        },
    };
    let env = std::env::var;
    let display = env("DISPLAY")?;
    let number = display
        .strip_prefix(':')
        .ok_or("not a local display")?
        .parse::<u32>()?;
    if number < 90
        || env("JIAN_CI_DISPLAY")? != display
        || env("GITHUB_ACTIONS")? != "true"
        || env("RUNNER_ENVIRONMENT")? != "github-hosted"
    {
        return Err("requires a private hosted Xvfb display".into());
    }
    let mut args = std::env::args().skip(1);
    let id = args.next().ok_or("missing window")?.parse::<u32>()?;
    let pid = args.next().ok_or("missing pid")?.parse::<u32>()?;
    let (conn, _) = x11rb::connect(None)?;
    let atom = |s: &[u8]| -> Result<_, Box<dyn std::error::Error>> {
        Ok(conn.intern_atom(true, s)?.reply()?.atom)
    };
    let title = conn
        .get_property(false, id, atom(b"_NET_WM_NAME")?, AtomEnum::ANY, 0, 64)?
        .reply()?;
    let owner = conn
        .get_property(false, id, atom(b"_NET_WM_PID")?, AtomEnum::CARDINAL, 0, 1)?
        .reply()?;
    let geo = conn.get_geometry(id)?.reply()?;
    if title.value != b"JianHostedGrid"
        || owner.value32().and_then(|mut it| it.next()) != Some(pid)
        || (geo.width, geo.height, geo.depth) != (900, 640, 24)
        || conn.setup().image_byte_order != ImageOrder::LSB_FIRST
        || conn.get_window_attributes(id)?.reply()?.map_state != MapState::VIEWABLE
        || conn.get_input_focus()?.reply()?.focus != id
    {
        return Err("wrong grid or focus".into());
    }
    conn.damage_query_version(1, 1)?.reply()?;
    conn.shm_query_version()?.reply()?;
    let file = File::from(memfd_create("jian-ci-observe", MemfdFlags::CLOEXEC)?);
    let mut data = vec![0u8; 900 * 560 * 4];
    file.set_len(data.len() as u64)?;
    let segment = conn.generate_id()?;
    conn.shm_attach_fd(segment, file.as_fd().try_clone_to_owned()?, false)?
        .check()?;
    let damage = conn.generate_id()?;
    conn.damage_create(damage, id, ReportLevel::RAW_RECTANGLES)?
        .check()?;
    while conn.poll_for_event()?.is_some() {}
    println!("ready");
    io::stdout().flush()?;
    for i in 0..40 {
        let color = if i % 2 == 0 {
            [203, 48, 137]
        } else {
            [87, 135, 16]
        };
        loop {
            let Event::DamageNotify(event) = conn.wait_for_event()? else {
                continue;
            };
            if event.damage != damage || event.drawable != id {
                continue;
            }
            let image = conn
                .shm_get_image(
                    id,
                    0,
                    0,
                    900,
                    560,
                    u32::MAX,
                    ImageFormat::Z_PIXMAP.into(),
                    segment,
                    0,
                )?
                .reply()?;
            if image.size as usize != data.len() {
                return Err("unexpected pixel format".into());
            }
            file.read_exact_at(&mut data, 0)?;
            if (0..100).all(|n| {
                let p = ((63 + n / 10 * 54) * 900 + 62 + n % 10 * 80) * 4;
                data[p..p + 3]
                    .iter()
                    .zip(color)
                    .all(|(c, expected)| c.abs_diff(expected) <= 6)
            }) {
                break;
            }
        }
        // Timestamp is taken in the controller after this message reaches it.
        println!("{}", i + 1);
        io::stdout().flush()?;
    }
    Ok(())
}
#[cfg(not(all(target_os = "linux", not(target_env = "ohos"), feature = "desktop")))]
fn main() {
    std::process::exit(77);
}
