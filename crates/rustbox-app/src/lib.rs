mod android_bridge;
mod app;

pub use app::RustBoxApp;

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("RustBoxVM"),
    );

    std::panic::set_hook(Box::new(|info| {
        log::error!("RustBoxVM PANIC: {info}");
    }));

    if let Some(internal) = app.internal_data_path() {
        log::info!("Using Android internal_data_path: {}", internal.display());
        android_bridge::set_internal_data_path(internal);
    } else if let Some(external) = app.external_data_path() {
        log::info!("Using Android external_data_path: {}", external.display());
        android_bridge::set_internal_data_path(external);
    }

    let mut native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        depth_buffer: 0,
        stencil_buffer: 0,
        multisampling: 0,
        vsync: true,
        persist_window: false,
        ..Default::default()
    };

    native_options.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_android_app(app);
    }));

    if let Err(err) = eframe::run_native(
        "RustBox VM",
        native_options,
        Box::new(|cc| Ok(Box::new(RustBoxApp::new(cc)))),
    ) {
        log::error!("eframe::run_native exited with error: {err}");
    }
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default().with_inner_size([1024.0, 660.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RustBox VM",
        native_options,
        Box::new(|cc| Ok(Box::new(RustBoxApp::new(cc)))),
    )
}
