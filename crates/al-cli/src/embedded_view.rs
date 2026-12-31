use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::unix::WindowExtUnix;
use tao::window::{Window, WindowBuilder};
use wry::WebViewBuilderExtUnix;
use wry::{WebView, WebViewBuilder};

pub fn open(url: &str) -> Result<(), String> {
    let mut event_loop = EventLoop::new();
    let (_window, webview) = create_embedded_window(url, &event_loop)?;
    let exit_code = run_until_window_closed(&mut event_loop);
    drop(webview);
    event_loop_result(exit_code)
}

fn create_embedded_window(
    url: &str,
    event_loop: &EventLoop<()>,
) -> Result<(Window, WebView), String> {
    let window = WindowBuilder::new()
        .with_title("AgentLang Project Viewer")
        .with_inner_size(LogicalSize::new(1360.0, 900.0))
        .build(event_loop)
        .map_err(|error| format!("cannot create AgentLang viewer window: {error}"))?;
    let container = window
        .default_vbox()
        .ok_or_else(|| "Tao window has no GTK container for the WebView".to_owned())?;
    let webview = WebViewBuilder::new()
        .with_url(url)
        .build_gtk(container)
        .map_err(|error| format!("cannot create embedded AgentLang WebView: {error}"))?;
    println!("AgentLang embedded WebView ready: {url}");
    Ok((window, webview))
}

fn run_until_window_closed(event_loop: &mut EventLoop<()>) -> i32 {
    event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if matches!(
            event,
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
        ) {
            *control_flow = ControlFlow::Exit;
        }
    })
}

fn event_loop_result(exit_code: i32) -> Result<(), String> {
    if exit_code == 0 {
        Ok(())
    } else {
        Err(format!(
            "AgentLang viewer event loop exited with code {exit_code}"
        ))
    }
}
