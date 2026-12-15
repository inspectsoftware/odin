use std::io::{Read, Write};
use std::os::raw::c_int;
use std::process::ExitCode;

use cef::args::Args;
use cef::*;

const WIDTH: c_int = 800;
const HEIGHT: c_int = 600;

#[derive(Clone)]
struct FallbackApp {
    url: String,
}

wrap_app! {
    struct AppBuilder {
        app: FallbackApp,
    }

    impl App {
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(BrowserProcessHandlerBuilder::new(self.app.clone()))
        }
    }
}

wrap_browser_process_handler! {
    struct BrowserProcessHandlerBuilder {
        app: FallbackApp,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            let window_info = WindowInfo {
                windowless_rendering_enabled: true as _,
                ..Default::default()
            };
            let browser_settings = BrowserSettings {
                windowless_frame_rate: 30,
                ..Default::default()
            };
            let mut client = ClientBuilder::new(RenderHandlerBuilder::new(FrameSink));
            browser_host_create_browser(
                Some(&window_info),
                Some(&mut client),
                Some(&self.app.url.as_str().into()),
                Some(&browser_settings),
                None,
                None,
            );
        }
    }
}

#[derive(Clone)]
struct FrameSink;

wrap_render_handler! {
    struct RenderHandlerBuilder {
        sink: FrameSink,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                rect.width = WIDTH;
                rect.height = HEIGHT;
            }
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            _type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: c_int,
            height: c_int,
        ) {
            if buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let bgra = unsafe { std::slice::from_raw_parts(buffer, (width * height * 4) as usize) };
            let mut out = std::io::stdout().lock();
            let sent = out
                .write_all(&(width as u32).to_le_bytes())
                .and_then(|_| out.write_all(&(height as u32).to_le_bytes()))
                .and_then(|_| out.write_all(bgra))
                .and_then(|_| out.flush());
            if sent.is_err() {
                std::process::exit(0);
            }
        }
    }
}

wrap_client! {
    struct ClientBuilder {
        render_handler: RenderHandler,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render_handler.clone())
        }
    }
}

fn main() -> ExitCode {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let url = std::env::var("ODIN_FALLBACK_URL").unwrap_or_else(|_| "https://example.com".into());
    let mut app = AppBuilder::new(FallbackApp { url });

    let code = execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    if code >= 0 {
        return ExitCode::from(code as u8);
    }

    let settings = Settings {
        no_sandbox: true as _,
        windowless_rendering_enabled: true as _,
        ..Default::default()
    };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut()) != 1 {
        return ExitCode::FAILURE;
    }

    std::thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        std::process::exit(0);
    });

    run_message_loop();
    shutdown();
    ExitCode::SUCCESS
}
