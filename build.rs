use image::{ImageBuffer, Rgba, RgbaImage};
use std::env;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Renders a crisp 24x24 pixel-art Prism/Sigma logo and upscales nearest-neighbor to `size x size`.
fn render_logo_rgba(size: u32) -> RgbaImage {
    let base = 24u32;
    let mut grid = vec![[0u8, 0, 0, 0]; (base * base) as usize];
    let mut set = |x: i32, y: i32, c: [u8; 4]| {
        if x >= 0 && y >= 0 && (x as u32) < base && (y as u32) < base {
            grid[(y as u32 * base + x as u32) as usize] = c;
        }
    };
    let mut rect = |x: i32, y: i32, w: i32, h: i32, c: [u8; 4]| {
        for py in y..(y + h) {
            for px in x..(x + w) {
                set(px, py, c);
            }
        }
    };

    // Rounded dark obsidian badge background so the icon stands out cleanly on light & dark Windows taskbars
    let card_border = [38, 46, 68, 255];
    let card_bg = [16, 20, 30, 255];
    rect(2, 1, 20, 22, card_border);
    rect(1, 2, 22, 20, card_border);
    rect(2, 2, 20, 20, card_bg);

    // Incoming white light beam on left
    let white = [255, 255, 255, 255];
    for x in 2..9 {
        rect(x, 12 - (x / 4), 1, 2, white);
    }

    // Outgoing rainbow spectrum beams on right
    let spectrum: [[u8; 4]; 6] = [
        [244, 78, 99, 255],
        [255, 168, 52, 255],
        [250, 226, 72, 255],
        [74, 214, 128, 255],
        [56, 198, 255, 255],
        [168, 114, 255, 255],
    ];
    for (i, col) in spectrum.iter().enumerate() {
        for dx in 0..7 {
            let x = 15 + dx;
            let y = 8 + i as i32 + (dx / 3);
            set(x, y, *col);
            set(x, y + 1, *col);
        }
    }

    // Central Equilateral Prism Triangle
    let prism_fill = [24, 30, 46, 255];
    let prism_edge = [230, 240, 255, 255];
    for row in 0..15 {
        let y = 4 + row;
        let half = (row + 1) / 2;
        for x in (12 - half)..=(12 + half) {
            let is_edge = x == 12 - half || x == 12 + half || row == 14;
            set(x, y, if is_edge { prism_edge } else { prism_fill });
        }
    }

    ImageBuffer::from_fn(size, size, |x, y| {
        let sx = ((x * base) / size).min(base - 1);
        let sy = ((y * base) / size).min(base - 1);
        Rgba(grid[(sy * base + sx) as usize])
    })
}

/// Builds a multi-resolution Windows `.ico` file containing PNG-encoded 16, 32, 48, 64, and 256px frames.
fn write_multi_size_ico(ico_path: &Path) {
    let sizes: [u32; 5] = [16, 32, 48, 64, 256];
    let mut png_blobs: Vec<(u32, Vec<u8>)> = Vec::new();

    for sz in sizes {
        let img = render_logo_rgba(sz);
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
            .expect("encode png for ico");
        png_blobs.push((sz, buf));
    }

    let count = png_blobs.len() as u16;
    let mut out: Vec<u8> = Vec::new();
    // ICONDIR header (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (count as u32) * 16;
    for (sz, blob) in &png_blobs {
        let dim_byte = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim_byte); // width
        out.push(dim_byte); // height
        out.push(0); // palette
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += blob.len() as u32;
    }

    for (_, blob) in &png_blobs {
        out.extend_from_slice(blob);
    }

    if let Some(p) = ico_path.parent() {
        let _ = fs::create_dir_all(p);
    }
    fs::write(ico_path, out).expect("write icon.ico");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let assets_dir = manifest_dir.join("assets");
    let _ = fs::create_dir_all(&assets_dir);

    let ico_path = assets_dir.join("icon.ico");
    let png_path = assets_dir.join("logo.png");

    write_multi_size_ico(&ico_path);
    render_logo_rgba(256)
        .save_with_format(&png_path, image::ImageFormat::Png)
        .expect("write logo.png");

    // Compile & embed Windows resource (.rc -> .o) so SigmaLauncher.exe has a real File Explorer / Shortcut icon!
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" {
        let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
        let rc_path = out_dir.join("sigma.rc");
        let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");

        let rc_content = format!(
            r#"1 ICON "{ico}"
1 VERSIONINFO
FILEVERSION 0,0,1,0
PRODUCTVERSION 0,0,1,0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "SigmaLauncher Open Source"
            VALUE "FileDescription", "SigmaLauncher - Pure-Rust Minecraft Launcher"
            VALUE "FileVersion", "0.0.1-alpha"
            VALUE "InternalName", "SigmaLauncher"
            VALUE "OriginalFilename", "SigmaLauncher.exe"
            VALUE "ProductName", "SigmaLauncher"
            VALUE "ProductVersion", "0.0.1-alpha"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#,
            ico = ico_escaped
        );
        fs::write(&rc_path, rc_content).expect("write sigma.rc");

        if target_env == "gnu" {
            let res_obj = out_dir.join("sigma_res.o");
            let status = Command::new("windres")
                .arg(&rc_path)
                .arg("-O")
                .arg("coff")
                .arg("-o")
                .arg(&res_obj)
                .status();
            if let Ok(st) = status {
                if st.success() && res_obj.exists() {
                    println!("cargo:rustc-link-arg-bins={}", res_obj.display());
                }
            }
        } else {
            let res_lib = out_dir.join("sigma.res");
            let status = Command::new("rc")
                .arg("/fo")
                .arg(&res_lib)
                .arg(&rc_path)
                .status();
            if let Ok(st) = status {
                if st.success() && res_lib.exists() {
                    println!("cargo:rustc-link-arg-bins={}", res_lib.display());
                }
            }
        }
    }
}
