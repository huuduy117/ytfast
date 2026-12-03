use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=../../assets/ytfast.ico");
    println!("cargo::rerun-if-changed=build.rs");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("../../assets/ytfast.ico");
    let ico_bytes = fs::read(&ico_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", ico_path.display()));

    let res_bytes = build_win32_icon_res(&ico_bytes);

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("ytfast.res");
    fs::write(&res_path, &res_bytes)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", res_path.display()));

    // Prefer a workspace-relative path (pure ASCII, no spaces) so MSVC link.exe/cvtres.exe
    // does not hit ANSI codepage issues on non-ASCII user directory paths.
    let workspace_root = manifest_dir.join("../..");
    let link_path = strip_prefix_canonical(&res_path, &workspace_root).unwrap_or(res_path);
    println!("cargo::rustc-link-arg-bin=ytfast={}", link_path.display());
}

fn strip_prefix_canonical(path: &Path, base: &Path) -> Option<PathBuf> {
    let p = fs::canonicalize(path).ok()?;
    let b = fs::canonicalize(base).ok()?;
    p.strip_prefix(&b).ok().map(PathBuf::from)
}

fn build_win32_icon_res(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6, "invalid ICO header");
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let icon_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert_eq!(reserved, 0, "invalid ICO reserved field");
    assert_eq!(icon_type, 1, "expected ICO type 1");
    assert!(count > 0, "ICO contains no images");

    let dir_end = 6 + count * 16;
    assert!(ico.len() >= dir_end, "truncated ICO directory");

    let mut res = Vec::with_capacity(ico.len() + 512);

    // 32-byte empty Win32 .res file signature header.
    write_res_header(&mut res, 0, 0, 0, 0, 0);

    // Emit each RT_ICON (type = 3) entry with resource ID 1..=count.
    let mut grp_entries = Vec::with_capacity(6 + count * 14);
    grp_entries.extend_from_slice(&ico[0..6]);

    for idx in 0..count {
        let entry_off = 6 + idx * 16;
        let entry = &ico[entry_off..entry_off + 16];
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let image_offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let image_end = image_offset
            .checked_add(bytes_in_res)
            .expect("ICO image offset overflow");
        assert!(image_end <= ico.len(), "truncated ICO image #{idx}");

        let icon_id = (idx + 1) as u16;
        write_res_header(&mut res, bytes_in_res as u32, 3, icon_id, 0x1030, 0x0409);
        res.extend_from_slice(&ico[image_offset..image_end]);
        pad_to_dword(&mut res);

        // GRPICONDIRENTRY: first 12 bytes of ICONDIRENTRY + 2-byte resource ID.
        grp_entries.extend_from_slice(&entry[0..12]);
        grp_entries.extend_from_slice(&icon_id.to_le_bytes());
    }

    // Emit RT_GROUP_ICON (type = 14) with resource ID 1.
    write_res_header(&mut res, grp_entries.len() as u32, 14, 1, 0x1030, 0x0409);
    res.extend_from_slice(&grp_entries);
    pad_to_dword(&mut res);

    res
}

fn write_res_header(
    buf: &mut Vec<u8>,
    data_size: u32,
    res_type: u16,
    res_id: u16,
    memory_flags: u16,
    language_id: u16,
) {
    buf.extend_from_slice(&data_size.to_le_bytes());
    buf.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize = 32 bytes
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&res_type.to_le_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&res_id.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    buf.extend_from_slice(&memory_flags.to_le_bytes());
    buf.extend_from_slice(&language_id.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // Version
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
}

fn pad_to_dword(buf: &mut Vec<u8>) {
    let rem = buf.len() % 4;
    if rem != 0 {
        buf.resize(buf.len() + (4 - rem), 0);
    }
}
