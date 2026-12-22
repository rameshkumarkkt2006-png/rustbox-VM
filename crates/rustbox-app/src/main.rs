fn main() -> eframe::Result<()> {
    #[cfg(not(target_os = "android"))]
    {
        rustbox_app::run_desktop()
    }
    #[cfg(target_os = "android")]
    {
        Ok(())
    }
}
