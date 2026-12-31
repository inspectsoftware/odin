use cef::*;

pub const PROCESS: &str = "process";

const OFF: &[&str] = &[
    "disable-auto-reload",
    "disable-background-networking",
    "disable-chrome-login-prompt",
    "disable-client-side-phishing-detection",
    "disable-component-update",
    "disable-default-apps",
    "disable-domain-reliability",
    "disable-popup-blocking",
    "disable-sync",
    "metrics-recording-only",
    "no-default-browser-check",
    "no-first-run",
    "no-pings",
];

const FEATURES_OFF: &str = "AutofillServerCommunication,CalculateNativeWinOcclusion,CertificateTransparencyComponentUpdater,InterestFeedContentSuggestions,MediaRouter,OptimizationHints,Translate";

wrap_render_process_handler! {
    struct Renderer;

    impl RenderProcessHandler {
        fn on_context_created(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _context: Option<&mut V8Context>) {
            let (Some(frame), Some(mut message)) = (frame.filter(|frame| frame.is_main() == 1), process_message_create(Some(&PROCESS.into()))) else {
                return;
            };
            if let Some(list) = message.argument_list() {
                list.set_int(0, std::process::id() as i32);
                frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
            }
        }
    }
}

wrap_browser_process_handler! {
    struct Starter {
        proxy: Option<String>,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            if self.proxy.is_some() {
                crate::data::use_proxy(self.proxy.as_deref());
            }
            crate::permits::take_back();
        }
    }
}

wrap_app! {
    pub struct Program {
        silent: bool,
        cache_bytes: Option<u64>,
        proxy: Option<String>,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let Some(line) = command_line else { return };
            if process_type.is_some_and(|kind| !kind.to_string().is_empty()) {
                return;
            }
            for switch in OFF {
                line.append_switch(Some(&(*switch).into()));
            }
            line.append_switch_with_value(Some(&"autoplay-policy".into()), Some(&"no-user-gesture-required".into()));
            line.append_switch_with_value(Some(&"disable-features".into()), Some(&FEATURES_OFF.into()));
            line.append_switch_with_value(
                Some(&"force-webrtc-ip-handling-policy".into()),
                Some(&"default_public_interface_only".into()),
            );
            if let Some(bytes) = self.cache_bytes {
                line.append_switch_with_value(Some(&"disk-cache-size".into()), Some(&bytes.min(i32::MAX as u64).to_string().as_str().into()));
            }
            if let Some(hosts) = std::env::var("ODIN_HOSTS").ok().filter(|_| self.silent) {
                line.append_switch_with_value(Some(&"host-resolver-rules".into()), Some(&hosts.as_str().into()));
            }
            if self.silent {
                line.append_switch(Some(&"mute-audio".into()));
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Starter::new(self.proxy.clone()))
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(Renderer::new())
        }
    }
}
