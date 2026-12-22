//! Gives the Windows executable its icon.
//!
//! The linker takes compiled resource files directly, and an icon needs so little of that format
//! that writing it here saves a dependency and the search for the Windows SDK's compiler.

use std::path::PathBuf;
use std::{env, fs};

const ICON: &str = "../../packaging/windows/zoidcraft.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const ENGLISH: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let icon = fs::read(ICON).expect("read the application icon");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("icon.res");
    fs::write(&out, icon_resources(&icon)).expect("write the icon resources");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// Turns an `.ico` file into a `.res` file: every image, and the group that lists them.
fn icon_resources(icon: &[u8]) -> Vec<u8> {
    let count = usize::from(u16::from_le_bytes([icon[4], icon[5]]));
    let mut res = Vec::new();
    add_resource(&mut res, 0, 0, 0, &[]);
    let mut group = icon[..6].to_vec();
    for (id, entry) in (1..).zip(icon[6..].as_chunks::<16>().0.iter().take(count)) {
        let field = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().expect("4 bytes"));
        let (size, offset) = (field(8) as usize, field(12) as usize);
        add_resource(&mut res, RT_ICON, id, ENGLISH, &icon[offset..offset + size]);
        // In a group the file offset is replaced by the image's resource ID.
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    add_resource(&mut res, RT_GROUP_ICON, 1, ENGLISH, &group);
    res
}

fn add_resource(res: &mut Vec<u8>, kind: u16, id: u16, language: u16, data: &[u8]) {
    const HEADER_BYTES: u32 = 32;
    const ORDINAL: u16 = 0xffff;
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&HEADER_BYTES.to_le_bytes());
    for half in [ORDINAL, kind, ORDINAL, id, 0, 0, 0, language, 0, 0, 0, 0] {
        res.extend_from_slice(&half.to_le_bytes());
    }
    res.extend_from_slice(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
