#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod actions;
mod catalog;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod devices;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod phone;
mod i18n;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod network;

use actions::Request;
use catalog::Settings;
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Fullscreen, WindowBuilder},
};

enum Message {
    Window(String),
    Language(i18n::Language),
    Response(String),
}

fn respond(proxy: &EventLoopProxy<Message>, id: u64, res: catalog::Result<Value>) {
    let answer = match res {
        Ok(v) => json!([id, v, null]),
        Err(e) => json!([id, null, catalog::friendly(e.as_ref())]),
    };
    let _ = proxy.send_event(Message::Response(format!("window.reply(...{answer})")));
}

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<Message>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let (width, height) = event_loop
        .primary_monitor()
        .map(|m| {
            let size = m.size().to_logical::<f64>(m.scale_factor());
            (
                (size.width - 32.).clamp(800., 1250.),
                (size.height - 90.).clamp(530., 828.),
            )
        })
        .unwrap_or((1140., 735.));
    let initial_settings = Settings::load();
    let language = initial_settings.language;
    let builder = WindowBuilder::new()
        .with_title(language.text("appName"))
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(760., 490.));
    #[cfg(target_os = "macos")]
    let builder = {
        use tao::platform::macos::WindowBuilderExtMacOS;
        builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_titlebar_buttons_hidden(true)
            .with_fullsize_content_view(true)
    };
    let window = builder
        .build(&event_loop)
        .expect(language.text("errWindow"));
    // Serialize writes. Keep directory reads and thumbnail decoding off the UI thread.
    let settings = Arc::new(Mutex::new(initial_settings));
    let (tx, rx) = mpsc::channel::<Request>();
    let (scan, scans) = mpsc::channel::<Request>();
    let (thumb, thumbs) = mpsc::channel::<Request>();
    // Keep at most one recursive size scan active, independent of navigation.
    let (measure, measures) = mpsc::channel::<Request>();
    let latest = Arc::new(AtomicU64::new(0));
    let active = latest.clone();
    let size_events = proxy.clone();
    std::thread::spawn(move || {
        for req in measures {
            let cancelled = || active.load(Ordering::Relaxed) != req.id;
            let result = if cancelled() {
                Ok(Value::Null)
            } else {
                catalog::folder_size(req.path.as_ref(), cancelled)
            };
            respond(&size_events, req.id, result);
        }
    });
    for receiver in [scans, thumbs] {
        let tasks = Arc::new(Mutex::new(receiver));
        for _ in 0..2 {
            let (proxy, settings, tasks) = (proxy.clone(), settings.clone(), tasks.clone());
            std::thread::spawn(move || {
                loop {
                    let next = tasks.lock().unwrap().recv();
                    let Ok(req) = next else { break };
                    let result = match req.op.as_str() {
                        #[cfg(any(target_os = "macos", target_os = "linux"))]
                        "devices" => devices::list(),
                        "list" => {
                            let snapshot = settings.lock().unwrap().clone();
                            catalog::list(&snapshot, &req.path, &req.name)
                        }
                        #[cfg(target_os = "macos")]
                        "volumes" => {
                            let home = dirs::home_dir().unwrap_or_else(|| "/".into());
                            Ok(Value::Array(catalog::volumes(&home)))
                        }
                        #[cfg(target_os = "macos")]
                        "discover" => network::discover(),
                        #[cfg(target_os = "macos")]
                        "applications" => macos::applications(req.path.as_ref()),
                        #[cfg(target_os = "macos")]
                        "terminal" => macos::terminal(req.path.as_ref()),
                        #[cfg(target_os = "linux")]
                        "terminal" => linux::terminal(req.path.as_ref()),
                        _ => actions::preview(&req),
                    };
                    respond(&proxy, req.id, result);
                }
            });
        }
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let panel_settings = settings.clone();
    let events = proxy.clone();
    std::thread::spawn(move || {
        for req in rx {
            let id = req.id;
            let mut snapshot = settings.lock().unwrap().clone();
            let changing_language = req.op == "language";
            let preference = changing_language || req.op == "server";
            let result = actions::apply(&mut snapshot, req);
            let saved = snapshot.save();
            if changing_language && result.is_ok() && saved.is_ok() {
                let _ = events.send_event(Message::Language(snapshot.language));
            }
            if !preference || saved.is_ok() {
                *settings.lock().unwrap() = snapshot;
            }
            respond(&events, id, result.and_then(|v| saved.map(|_| v)));
        }
    });
    let initial = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir())
        .and_then(|p| std::path::absolute(p).ok());
    let html = include_str!("../ui/index.html")
        .replace("/*CSS*/", include_str!("../ui/style.css"))
        .replace(
            "/*JS*/",
            &[
                include_str!("../ui/icons.js"),
                &format!("const translations = {};", *i18n::MESSAGES),
                include_str!("../ui/i18n.js"),
                include_str!("../ui/app.js"),
                include_str!("../ui/network.js"),
                include_str!("../ui/devices.js"),
                include_str!("../ui/commands.js"),
            ]
            .join("\n"),
        );
    #[cfg(target_os = "linux")]
    let parent = {
        use gtk::prelude::GtkWindowExt;
        window.gtk_window().set_icon_name(Some("file-exp"));
        window.gtk_window().clone()
    };
    #[cfg(target_os = "macos")]
    let network_tx = {
        let (network_tx, requests) = mpsc::channel::<Request>();
        let events = proxy.clone();
        // Keep the system sign-in dialog off the directory and file operation queues.
        std::thread::spawn(move || {
            for request in requests {
                let result = match request.op.as_str() {
                    "connect" => network::connect(&request.path),
                    "disconnect" => network::disconnect(&request.path),
                    _ => unreachable!(),
                };
                respond(&events, request.id, result);
            }
        });
        network_tx
    };
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let phone_tx = {
        let (tx, requests) = mpsc::channel::<Request>();
        let events = proxy.clone();
        // Keep USB transfers off the folder queue and serialize exclusive MTP sessions.
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let mut session = None;
            loop {
                let request = if session.is_some() {
                    match requests.recv_timeout(std::time::Duration::from_secs(8)) {
                        Ok(req) => req,
                        Err(_) => {
                            session = None;
                            continue;
                        }
                    }
                } else {
                    let Ok(req) = requests.recv() else { break };
                    req
                };
                let result = match &runtime {
                    Ok(rt) => phone::handle(rt, &request, &mut session),
                    Err(_) => Err("errPhoneRead".into()),
                };
                respond(&events, request.id, result);
            }
        });
        tx
    };
    let web = wry::WebViewBuilder::new()
        .with_incognito(true)
        .with_initialization_script(format!(
            "window.startPath={};window.initialLanguage='{}';window.platform='{}';window.customFrame=window.platform==='macos';",
            json!(initial),
            language.code(),
            std::env::consts::OS
        ))
        .with_html(html)
        .with_navigation_handler(|url| url == "about:blank")
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            let Ok(r) = serde_json::from_str::<Request>(req.body()) else {
                return;
            };
            match r.op.as_str() {
                "window" => {
                    let _ = proxy.send_event(Message::Window(r.name));
                }
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                "phoneList" | "phonePreview" | "phoneThumb" | "phoneOpen" | "phoneCopy" => {
                    let _ = phone_tx.send(r);
                }
                "list" | "devices" => {
                    let _ = scan.send(r);
                }
                #[cfg(target_os = "macos")]
                "connect" | "disconnect" => {
                    let _ = network_tx.send(r);
                }
                #[cfg(target_os = "macos")]
                "volumes" | "discover" | "applications" | "terminal" => {
                    let _ = scan.send(r);
                }
                #[cfg(target_os = "macos")]
                "chooseApplication" => {
                    let language = panel_settings.lock().unwrap().language;
                    respond(&proxy, r.id, macos::choose_application(language));
                }
                #[cfg(target_os = "macos")]
                "copyPath" => {
                    let clipboard = objc2_app_kit::NSPasteboard::generalPasteboard();
                    respond(&proxy, r.id, macos::copy_path(&r.path, &clipboard));
                }
                #[cfg(target_os = "linux")]
                "terminal" => {
                    let _ = scan.send(r);
                }
                #[cfg(target_os = "linux")]
                "chooseApplication" => {
                    let language = panel_settings.lock().unwrap().language;
                    respond(&proxy, r.id, linux::choose_application(&parent, r.path.as_ref(), language));
                }
                #[cfg(target_os = "linux")]
                "copyPath" => respond(&proxy, r.id, linux::copy_path(&r.path)),
                "folderSize" => {
                    latest.store(r.id, Ordering::Relaxed);
                    let _ = measure.send(r);
                }
                "cancelSize" => latest.store(0, Ordering::Relaxed),
                "thumb" | "text" => {
                    let _ = thumb.send(r);
                }
                _ => {
                    let _ = tx.send(r);
                }
            }
        });
    #[cfg(not(target_os = "linux"))]
    let view = web.build(&window)?;
    #[cfg(target_os = "linux")]
    let view = {
        use wry::WebViewBuilderExtUnix;
        web.build_gtk(window.default_vbox().unwrap())?
    };
    let mut was_fullscreen = false;
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
            Event::MainEventsCleared => {
                // macOS may also leave full screen through its own window controls.
                let active = window.fullscreen().is_some();
                if active != was_fullscreen {
                    was_fullscreen = active;
                    let _ = view.evaluate_script(&format!("window.showFullscreen?.({active})"));
                }
            }
            Event::UserEvent(Message::Language(language)) => {
                window.set_title(language.text("appName"));
            }
            Event::UserEvent(Message::Response(js)) => {
                let _ = view.evaluate_script(&js);
            }
            Event::UserEvent(Message::Window(name)) => match name.as_str() {
                "close" => *flow = ControlFlow::Exit,
                "min" => window.set_minimized(true),
                "max" => {
                    let enter = window.fullscreen().is_none();
                    window.set_fullscreen(enter.then_some(Fullscreen::Borderless(None)));
                }
                "exitFullscreen" => window.set_fullscreen(None),
                "drag" if window.fullscreen().is_none() => {
                    let _ = window.drag_window();
                }
                _ => {}
            },
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests;
