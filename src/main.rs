#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod acl;
mod app;
mod backend;
mod form;
mod health;
mod i18n;
mod model;
mod platform;
mod portal;
mod status;
mod storage;
mod theme;
mod tray;

use std::{path::PathBuf, process::ExitCode};

const WINDOW_TITLE: &str = "Easytier GUI: v2.7.1 · Rust";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            if !std::env::args().any(|arg| arg == "--smoke-test" || arg == "--daemon") {
                rfd::MessageDialog::new().set_title("EasyTier GUI")
                    .set_description(format!("{error:#}")).set_level(rfd::MessageLevel::Error).show();
            }
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<ExitCode> {
    easytier::utils::init_crypto_provider();
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "--smoke-test") {
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        runtime.block_on(backend::smoke_test())?;
        return Ok(ExitCode::SUCCESS);
    }
    // The same executable hosts the original core when installed as a system service.
    if !args.is_empty() && !args.iter().any(|arg|
        ["--no-tray", "--screenshot", "--data-dir", "--no-elevate"].contains(&arg.as_str()))
    {
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        return Ok(runtime.block_on(easytier::core::main()));
    }
    fn arg_value(args: &[String], flag: &str) -> Option<String> {
        args.windows(2).find(|pair| pair[0] == flag).map(|pair| pair[1].clone())
    }
    if let Some(path) = arg_value(&args, "--data-dir") {
        storage::set_data_dir(PathBuf::from(path))?;
    }
    let Some(_single) = platform::SingleInstance::acquire()? else { return Ok(ExitCode::SUCCESS) };
    let prefs = storage::Preferences::load()?;
    #[cfg(windows)]
    if prefs.profile.mode != "remote" && !args.iter().any(|arg| arg == "--no-elevate")
        && !platform::is_elevated()?
    {
        let mut elevated_args = args.clone();
        if arg_value(&args, "--data-dir").is_none() {
            elevated_args.extend(["--data-dir".into(), storage::data_dir().to_string_lossy().into_owned()]);
        }
        // Release the instance mutex before the elevated child starts.
        drop(_single);
        platform::relaunch_elevated(&elevated_args)?;
        return Ok(ExitCode::SUCCESS);
    }
    let log_dir = storage::data_dir().join("logs");
    std::fs::create_dir_all(&log_dir)?;
    let logging = easytier::common::config::LoggingConfig::builder()
        .file_logger(easytier::common::config::FileLoggerConfig {
            dir: Some(log_dir.to_string_lossy().into()), level: Some("warn".into()), file: None, size_mb: None, count: None,
        }).build();
    let _logging = easytier::common::log::init(&logging, true).ok();
    let image = image::load_from_memory(include_bytes!("../assets/icon.png"))?.into_rgba8();
    let (width, height) = image.dimensions();
    let icon = eframe::egui::IconData { rgba: image.into_raw(), width, height };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE).with_inner_size([800.0, 600.0])
            .with_min_inner_size([480.0, 360.0]).with_icon(icon)
            .with_app_id("com.easytier.native"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let no_tray = args.iter().any(|arg| arg == "--no-tray");
    let screenshot = arg_value(&args, "--screenshot").map(PathBuf::from);
    eframe::run_native(WINDOW_TITLE, options, Box::new(move |cc|
        Ok(Box::new(app::App::new(cc, prefs, no_tray, screenshot)))
    )).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok(ExitCode::SUCCESS)
}
