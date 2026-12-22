#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod ui;

use eframe::egui;
use std::sync::Arc;

fn build_app_icon() -> egui::IconData {
    let src = ui::icons::make_prism_logo();
    let scale = 3usize;
    let w = src.size[0] * scale;
    let h = src.size[1] * scale;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let sx = x / scale;
            let sy = y / scale;
            let c = src.pixels[sy * src.size[0] + sx];
            let idx = (y * w + x) * 4;
            rgba[idx] = c.r();
            rgba[idx + 1] = c.g();
            rgba[idx + 2] = c.b();
            rgba[idx + 3] = c.a();
        }
    }
    egui::IconData {
        rgba,
        width: w as u32,
        height: h as u32,
    }
}

fn parse_launch_arg() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--launch" || a == "-l" {
            return args.next();
        }
    }
    None
}

fn main() -> eframe::Result<()> {
    let auto_launch_instance = parse_launch_arg();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Tokio runtime olusturulamadi");
    let handle = rt.handle().clone();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SigmaLauncher v0.0.1-alpha")
            .with_inner_size([1180.0, 740.0])
            .with_min_inner_size([900.0, 580.0])
            .with_icon(Arc::new(build_app_icon())),
        ..Default::default()
    };

    let result = eframe::run_native(
        "SigmaLauncher",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(ui::app::SigmaApp::new(
                cc,
                handle,
                auto_launch_instance,
            )))
        }),
    );

    rt.shutdown_background();
    result
}
