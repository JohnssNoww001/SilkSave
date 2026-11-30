slint::include_modules!();

use std::sync::Arc;
use snapsave_core::extractors::ExtractorRegistry;
use snapsave_core::link::detect_platform;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let main_window = MainWindow::new()?;
    let ui_weak = main_window.as_weak();

    let extractors = Arc::new(ExtractorRegistry::new());
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .cookie_store(true)
        .build()?;

    // Trigger extract callback
    let ext_clone = Arc::clone(&extractors);
    let client_clone = client.clone();
    let ui_extract = ui_weak.clone();
    main_window.on_trigger_extract(move |url| {
        let (platform, cleaned_url) = detect_platform(&url);
        let ext = Arc::clone(&ext_clone);
        let http = client_clone.clone();
        let ui_handle = ui_extract.clone();
        
        tokio::spawn(async move {
            let res = ext.extract(&http, &cleaned_url).await;
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui_handle.upgrade() {
                    match res {
                        Ok(info) => {
                            ui.set_media_title(info.title.into());
                            ui.set_media_platform(platform.to_string().into());
                            ui.set_status_message("Extracted successfully with Silk Save core!".into());
                        }
                        Err(e) => {
                            ui.set_status_message(format!("Extract notice: {}", e).into());
                        }
                    }
                }
            });
        });
    });

    // Trigger download callback
    main_window.on_trigger_download(move |url, fmt| {
        println!("Starting download for {url} with format {fmt}");
    });

    // Unlock vault callback
    main_window.on_unlock_vault(move || {
        println!("Vault unlocked with master key!");
    });

    main_window.run()?;
    Ok(())
}
