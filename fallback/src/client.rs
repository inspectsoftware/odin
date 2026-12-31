use std::ffi::c_int;

use cef::*;
use odin_link::{Asking, News, PageId, Pick, Progress, Spot, is_outside, pack};

use crate::app::PROCESS;
use crate::data::trail;
use crate::frames::{Area, Source};
use crate::pages::{self, Request};
use crate::permits;
use crate::shield;
use crate::wire::say;

const ICON: u32 = 32;

pub fn text(value: Option<&CefString>) -> String {
    value.map(ToString::to_string).unwrap_or_default()
}

pub fn free(value: CefStringUserfree) -> String {
    CefString::from(&value).to_string()
}

fn some(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn is_main(frame: &Option<&mut Frame>) -> bool {
    frame.as_ref().is_none_or(|frame| frame.is_main() == 1)
}

wrap_client! {
    pub struct Window {
        page: PageId,
    }

    impl Client {
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(Menus::new(self.page))
        }

        fn dialog_handler(&self) -> Option<DialogHandler> {
            Some(Choosers::new(self.page))
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Display::new(self.page))
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(Downloads::new(self.page))
        }

        fn find_handler(&self) -> Option<FindHandler> {
            Some(Finder::new(self.page))
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(Permissions::new(self.page))
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(Dialogs::new(self.page))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Life::new(self.page))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Loads::new(self.page))
        }

        fn render_handler(&self) -> Option<RenderHandler> {
            Some(Painter::new(self.page))
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requests::new(self.page))
        }

        fn on_process_message_received(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _source: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> c_int {
            let Some(message) = message.filter(|message| free(message.name()) == PROCESS) else { return 0 };
            if let Some(list) = message.argument_list() {
                say(News::Process { page: self.page, pid: list.int(0) as u32 });
            }
            1
        }
    }
}

wrap_render_handler! {
    struct Painter {
        page: PageId,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let Some(rect) = rect else { return };
            let (width, height) = pages::page(self.page, |page| {
                let scale = page.size.scale.max(0.1);
                ((page.size.width as f32 / scale).ceil() as c_int, (page.size.height as f32 / scale).ceil() as c_int)
            })
            .unwrap_or((1, 1));
            *rect = Rect { x: 0, y: 0, width: width.max(1), height: height.max(1) };
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, screen_info: Option<&mut ScreenInfo>) -> c_int {
            let Some(info) = screen_info else { return 0 };
            let Some(size) = pages::page(self.page, |page| page.size) else { return 0 };
            info.device_scale_factor = size.scale.max(0.1);
            info.depth = 24;
            info.depth_per_component = 8;
            info.is_monochrome = 0;
            info.rect = Rect {
                x: 0,
                y: 0,
                width: (size.width as f32 / info.device_scale_factor).ceil() as c_int,
                height: (size.height as f32 / info.device_scale_factor).ceil() as c_int,
            };
            info.available_rect = info.rect.clone();
            1
        }

        fn screen_point(
            &self,
            _browser: Option<&mut Browser>,
            view_x: c_int,
            view_y: c_int,
            screen_x: Option<&mut c_int>,
            screen_y: Option<&mut c_int>,
        ) -> c_int {
            if let (Some(x), Some(y)) = (screen_x, screen_y) {
                (*x, *y) = (view_x, view_y);
                return 1;
            }
            0
        }

        fn on_popup_show(&self, browser: Option<&mut Browser>, show: c_int) {
            pages::page(self.page, |page| page.frames.popup_shown(show == 1));
            if show == 1 {
                if let Some(host) = browser.and_then(|browser| browser.host()) {
                    host.invalidate(PaintElementType::VIEW);
                }
            } else {
                pages::draw(self.page, |frames, card| frames.pending(card));
            }
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            let Some(rect) = rect else { return };
            pages::page(self.page, |page| {
                let scale = page.size.scale;
                page.frames.popup_moved(Area {
                    x: (rect.x as f32 * scale).round() as i32,
                    y: (rect.y as f32 * scale).round() as i32,
                    width: (rect.width.max(0) as f32 * scale).round() as u32,
                    height: (rect.height.max(0) as f32 * scale).round() as u32,
                });
            });
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: c_int,
            height: c_int,
        ) {
            if buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let pixels = unsafe { std::slice::from_raw_parts(buffer, width as usize * height as usize * 4) };
            pages::draw(self.page, |frames, card| {
                frames.painted(card, Source::Pixels(pixels, width as u32, height as u32), type_ == PaintElementType::POPUP)
            });
        }

        fn on_accelerated_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            let Some(info) = info else { return };
            let seen = &info.extra.visible_rect;
            let area = match seen.width > 0 && seen.height > 0 {
                true => Area { x: seen.x, y: seen.y, width: seen.width as u32, height: seen.height as u32 },
                false => Area {
                    x: 0,
                    y: 0,
                    width: info.extra.coded_size.width.max(0) as u32,
                    height: info.extra.coded_size.height.max(0) as u32,
                },
            };
            pages::draw(self.page, |frames, card| {
                frames.painted(card, Source::Handle(info.shared_texture_handle, area), type_ == PaintElementType::POPUP)
            });
        }

        fn on_virtual_keyboard_requested(&self, _browser: Option<&mut Browser>, input_mode: TextInputMode) {
            say(News::Field { page: self.page, on: input_mode != TextInputMode::NONE });
        }

        fn on_ime_composition_range_changed(
            &self,
            _browser: Option<&mut Browser>,
            _selected_range: Option<&Range>,
            character_bounds: Option<&[Rect]>,
        ) {
            let Some(rect) = character_bounds.and_then(|bounds| bounds.last()) else { return };
            let scale = pages::page(self.page, |page| page.size.scale).unwrap_or(1.0);
            let pixels = |value: c_int| (value as f32 * scale).round() as i32;
            say(News::Caret {
                page: self.page,
                x: pixels(rect.x),
                y: pixels(rect.y),
                width: pixels(rect.width),
                height: pixels(rect.height),
            });
        }
    }
}

wrap_life_span_handler! {
    struct Life {
        page: PageId,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            popup_id: c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: c_int,
            _popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut c_int>,
        ) -> c_int {
            if user_gesture == 0 {
                say(News::Blocked { page: self.page, url: text(target_url) });
                return 1;
            }
            let url = text(target_url);
            if is_outside(&url) {
                say(News::Outside { page: self.page, url });
                return 1;
            }
            let tab = target_disposition == WindowOpenDisposition::NEW_FOREGROUND_TAB
                || target_disposition == WindowOpenDisposition::NEW_BACKGROUND_TAB;
            if tab && url.starts_with("http") {
                let front = target_disposition == WindowOpenDisposition::NEW_FOREGROUND_TAB;
                say(News::Popup { page: self.page, child: None, url, front });
                return 1;
            }
            let (Some(window), Some(client), Some(settings)) = (window_info, client, settings) else { return 1 };
            let child = pages::child(self.page, popup_id);
            *window = pages::window();
            *settings = pages::settings();
            *client = Some(Window::new(child));
            say(News::Popup {
                page: self.page,
                child: Some(child),
                url,
                front: target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB,
            });
            0
        }

        fn on_before_popup_aborted(&self, _browser: Option<&mut Browser>, popup_id: c_int) {
            pages::aborted(self.page, popup_id);
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                pages::created(self.page, browser.clone());
            }
        }

        fn do_close(&self, _browser: Option<&mut Browser>) -> c_int {
            pages::only_asked(self.page) as c_int
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            pages::closed(self.page);
        }
    }
}

wrap_download_image_callback! {
    struct IconReady {
        page: PageId,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(
            &self,
            _image_url: Option<&CefString>,
            _http_status_code: c_int,
            image: Option<&mut Image>,
        ) {
            let Some(image) = image else { return };
            let (mut width, mut height) = (0, 0);
            let Some(pixels) = image.as_bitmap(
                1.0,
                ColorType::RGBA_8888,
                AlphaType::POSTMULTIPLIED,
                Some(&mut width),
                Some(&mut height),
            ) else {
                return;
            };
            let size = pixels.size();
            if width <= 0 || height <= 0 || size != width as usize * height as usize * 4 {
                return;
            }
            let bytes = unsafe { std::slice::from_raw_parts(pixels.raw_data().cast::<u8>(), size) };
            say(News::Icon { page: self.page, width: width as u32, height: height as u32, rgba: pack(bytes) });
        }
    }
}

wrap_display_handler! {
    struct Display {
        page: PageId,
    }

    impl DisplayHandler {
        fn on_address_change(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            if is_main(&frame) {
                if let Some(host) = browser.and_then(|browser| browser.host()) {
                    host.navigation_entries(Some(&mut trail(self.page)), 0);
                }
                say(News::Address { page: self.page, url: text(url) });
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            say(News::Title { page: self.page, title: text(title) });
        }

        fn on_favicon_urlchange(&self, browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            let Some(host) = browser.and_then(|browser| browser.host()) else { return };
            let Some(url) = icon_urls.and_then(|urls| urls.clone().into_iter().next()) else { return };
            let mut ready = IconReady::new(self.page);
            host.download_image(Some(&url.as_str().into()), 1, ICON, 0, Some(&mut ready));
        }

        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: c_int) {
            say(News::Fullscreen { page: self.page, on: fullscreen == 1 });
        }

        fn on_tooltip(&self, _browser: Option<&mut Browser>, text: Option<&mut CefString>) -> c_int {
            say(News::Hint { page: self.page, text: text.map(|text| text.to_string()).unwrap_or_default() });
            1
        }

        fn on_status_message(&self, _browser: Option<&mut Browser>, value: Option<&CefString>) {
            say(News::Status { page: self.page, text: text(value) });
        }

        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            _level: LogSeverity,
            _message: Option<&CefString>,
            _source: Option<&CefString>,
            _line: c_int,
        ) -> c_int {
            1
        }

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: cef::sys::HCURSOR,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> c_int {
            say(News::Cursor { page: self.page, name: cursor(type_).into() });
            1
        }
    }
}

fn cursor(kind: CursorType) -> &'static str {
    let known = [
        (CursorType::CROSS, "crosshair"),
        (CursorType::HAND, "pointer"),
        (CursorType::IBEAM, "text"),
        (CursorType::WAIT, "wait"),
        (CursorType::HELP, "help"),
        (CursorType::EASTRESIZE, "e-resize"),
        (CursorType::NORTHRESIZE, "n-resize"),
        (CursorType::NORTHEASTRESIZE, "ne-resize"),
        (CursorType::NORTHWESTRESIZE, "nw-resize"),
        (CursorType::SOUTHRESIZE, "s-resize"),
        (CursorType::SOUTHEASTRESIZE, "se-resize"),
        (CursorType::SOUTHWESTRESIZE, "sw-resize"),
        (CursorType::WESTRESIZE, "w-resize"),
        (CursorType::NORTHSOUTHRESIZE, "ns-resize"),
        (CursorType::EASTWESTRESIZE, "ew-resize"),
        (CursorType::NORTHEASTSOUTHWESTRESIZE, "nesw-resize"),
        (CursorType::NORTHWESTSOUTHEASTRESIZE, "nwse-resize"),
        (CursorType::COLUMNRESIZE, "col-resize"),
        (CursorType::ROWRESIZE, "row-resize"),
        (CursorType::MOVE, "move"),
        (CursorType::VERTICALTEXT, "vertical-text"),
        (CursorType::CELL, "cell"),
        (CursorType::CONTEXTMENU, "context-menu"),
        (CursorType::ALIAS, "alias"),
        (CursorType::PROGRESS, "progress"),
        (CursorType::NODROP, "no-drop"),
        (CursorType::COPY, "copy"),
        (CursorType::NONE, "none"),
        (CursorType::NOTALLOWED, "not-allowed"),
        (CursorType::ZOOMIN, "zoom-in"),
        (CursorType::ZOOMOUT, "zoom-out"),
        (CursorType::GRAB, "grab"),
        (CursorType::GRABBING, "grabbing"),
    ];
    known.iter().find(|(known, _)| *known == kind).map_or("default", |(_, name)| name)
}

wrap_load_handler! {
    struct Loads {
        page: PageId,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: c_int,
            can_go_back: c_int,
            can_go_forward: c_int,
        ) {
            say(News::Loading {
                page: self.page,
                loading: is_loading == 1,
                back: can_go_back == 1,
                forward: can_go_forward == 1,
            });
        }

        fn on_load_start(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition_type: TransitionType) {
            if is_main(&frame) {
                permits::left(self.page);
                shield::make_sure(self.page);
                pages::dress(self.page);
                if frame.is_none_or(|frame| !free(frame.url()).starts_with("chrome-error:")) {
                    say(News::Begun { page: self.page });
                }
            }
        }

        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: c_int) {
            if is_main(&frame) {
                say(News::Loaded { page: self.page, status: http_status_code });
            }
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            if !is_main(&frame) || error_code == Errorcode::ABORTED || error_code == Errorcode::INVALID_AUTH_CREDENTIALS {
                return;
            }
            let code: cef::sys::cef_errorcode_t = error_code.into();
            say(News::Failed {
                page: self.page,
                url: text(failed_url),
                code: code as i32,
                reason: text(error_text),
            });
        }
    }
}

wrap_request_handler! {
    struct Requests {
        page: PageId,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut cef::Request>,
            _user_gesture: c_int,
            _is_redirect: c_int,
        ) -> c_int {
            let url = request.map(|request| free(request.url())).unwrap_or_default();
            if !is_outside(&url) {
                return 0;
            }
            say(News::Outside { page: self.page, url });
            1
        }

        fn on_open_urlfrom_tab(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: c_int,
        ) -> c_int {
            say(News::Popup {
                page: self.page,
                child: None,
                url: text(target_url),
                front: target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB,
            });
            1
        }

        fn resource_request_handler(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut cef::Request>,
            _is_navigation: c_int,
            _is_download: c_int,
            request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut c_int>,
        ) -> Option<ResourceRequestHandler> {
            let top = browser.and_then(|browser| browser.main_frame()).map(|frame| free(frame.url()));
            let inner = !is_main(&frame);
            shield::guard(Some(self.page), top.unwrap_or_default(), text(request_initiator), inner, request?)
        }

        fn auth_credentials(
            &self,
            _browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            is_proxy: c_int,
            host: Option<&CefString>,
            _port: c_int,
            realm: Option<&CefString>,
            _scheme: Option<&CefString>,
            callback: Option<&mut AuthCallback>,
        ) -> c_int {
            let Some(callback) = callback else { return 0 };
            let mut task = AskLogin::new(self.page, text(host), text(realm), is_proxy == 1, callback.clone());
            post_task(ThreadId::UI, Some(&mut task));
            1
        }

        fn on_select_client_certificate(
            &self,
            _browser: Option<&mut Browser>,
            _is_proxy: c_int,
            _host: Option<&CefString>,
            _port: c_int,
            _certificates: Option<&[Option<X509Certificate>]>,
            callback: Option<&mut SelectClientCertificateCallback>,
        ) -> c_int {
            if let Some(callback) = callback {
                callback.select(None);
            }
            1
        }

        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: c_int,
            error_string: Option<&CefString>,
        ) {
            say(News::Crashed { page: self.page, reason: text(error_string) });
        }
    }
}

wrap_task! {
    struct AskLogin {
        page: PageId,
        host: String,
        realm: String,
        proxy: bool,
        callback: AuthCallback,
    }

    impl Task {
        fn execute(&self) {
            let request = pages::request(Request::Login(self.callback.clone()));
            say(News::Login {
                page: self.page,
                request,
                host: self.host.clone(),
                realm: self.realm.clone(),
                proxy: self.proxy,
            });
        }
    }
}

wrap_jsdialog_handler! {
    struct Dialogs {
        page: PageId,
    }

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut c_int>,
        ) -> c_int {
            let Some(callback) = callback else { return 0 };
            let kind = match dialog_type {
                kind if kind == JsdialogType::CONFIRM => Asking::Confirm,
                kind if kind == JsdialogType::PROMPT => Asking::Prompt,
                _ => Asking::Alert,
            };
            let request = pages::request(Request::Dialog(callback.clone()));
            say(News::Dialog {
                page: self.page,
                request,
                kind,
                site: text(origin_url),
                message: text(message_text),
                text: text(default_prompt_text),
            });
            1
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> c_int {
            let Some(callback) = callback else { return 0 };
            let request = pages::request(Request::Leave(callback.clone(), self.page));
            say(News::Dialog {
                page: self.page,
                request,
                kind: Asking::Leave,
                site: String::new(),
                message: String::new(),
                text: String::new(),
            });
            1
        }
    }
}

wrap_context_menu_handler! {
    struct Menus {
        page: PageId,
    }

    impl ContextMenuHandler {
        fn run_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            _model: Option<&mut MenuModel>,
            callback: Option<&mut RunContextMenuCallback>,
        ) -> c_int {
            if let Some(params) = params {
                let scale = pages::page(self.page, |page| page.size.scale).unwrap_or(1.0);
                let kind = params.media_type();
                let source = some(free(params.source_url()));
                let image = kind == ContextMenuMediaType::IMAGE;
                let media = kind == ContextMenuMediaType::VIDEO || kind == ContextMenuMediaType::AUDIO;
                say(News::Menu {
                    page: self.page,
                    spot: Spot {
                        x: (params.xcoord() as f32 * scale).round() as i32,
                        y: (params.ycoord() as f32 * scale).round() as i32,
                        link: some(free(params.link_url())),
                        image: source.clone().filter(|_| image),
                        media: source.filter(|_| media),
                        selection: free(params.selection_text()),
                        editable: params.is_editable() == 1,
                    },
                });
            }
            if let Some(callback) = callback {
                callback.cancel();
            }
            1
        }
    }
}

wrap_dialog_handler! {
    struct Choosers {
        page: PageId,
    }

    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            mode: FileDialogMode,
            _title: Option<&CefString>,
            default_file_path: Option<&CefString>,
            _accept_filters: Option<&mut CefStringList>,
            accept_extensions: Option<&mut CefStringList>,
            _accept_descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> c_int {
            let Some(callback) = callback else { return 0 };
            let pick = match mode {
                mode if mode == FileDialogMode::OPEN_MULTIPLE => Pick::Many,
                mode if mode == FileDialogMode::OPEN_FOLDER => Pick::Folder,
                mode if mode == FileDialogMode::SAVE => Pick::Save,
                _ => Pick::One,
            };
            let extensions = accept_extensions
                .map(|list| list.clone().into_iter().collect::<Vec<_>>())
                .unwrap_or_default()
                .iter()
                .flat_map(|group| group.split(';'))
                .map(|extension| extension.trim_start_matches('.').to_owned())
                .filter(|extension| !extension.is_empty())
                .collect();
            let request = pages::request(Request::Files(callback.clone()));
            say(News::Files { page: self.page, request, pick, name: text(default_file_path), extensions });
            1
        }
    }
}

wrap_find_handler! {
    struct Finder {
        page: PageId,
    }

    impl FindHandler {
        fn on_find_result(
            &self,
            _browser: Option<&mut Browser>,
            _identifier: c_int,
            count: c_int,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: c_int,
            final_update: c_int,
        ) {
            say(News::Found { page: self.page, total: count, current: active_match_ordinal, last: final_update == 1 });
        }
    }
}

wrap_download_handler! {
    struct Downloads {
        page: PageId,
    }

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> c_int {
            1
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> c_int {
            let (Some(item), Some(callback)) = (download_item, callback) else { return 0 };
            let request = pages::request(Request::Save(callback.clone(), item.id()));
            say(News::Save {
                page: self.page,
                request,
                download: item.id(),
                url: free(item.url()),
                name: text(suggested_name),
                mime: free(item.mime_type()),
                total: item.total_bytes(),
            });
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else { return };
            let progress = Progress {
                download: item.id(),
                received: item.received_bytes(),
                total: item.total_bytes(),
                speed: item.current_speed(),
                path: free(item.full_path()),
                done: item.is_complete() == 1,
                cancelled: item.is_canceled() == 1,
                failed: item.is_interrupted() == 1,
                paused: item.is_paused() == 1,
            };
            if let Some(callback) = callback {
                pages::download_seen(progress.download, callback.clone(), progress.done || progress.cancelled);
            }
            say(News::Progress { page: self.page, progress });
        }
    }
}

wrap_permission_handler! {
    struct Permissions {
        page: PageId,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> c_int {
            let Some(callback) = callback else { return 0 };
            const MICROPHONE: u32 = 1;
            const CAMERA: u32 = 2;
            if requested_permissions & !(MICROPHONE | CAMERA) != 0 {
                callback.cancel();
                say(News::ScreenWanted { page: self.page });
                return 1;
            }
            let wants = [(CAMERA, "camera"), (MICROPHONE, "microphone")]
                .into_iter()
                .filter(|(bit, _)| requested_permissions & bit != 0)
                .map(|(_, name)| name.to_owned())
                .collect();
            let request = pages::request(Request::Media(callback.clone(), requested_permissions));
            say(News::Permission { page: self.page, request, site: text(requesting_origin), wants });
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> c_int {
            let Some(callback) = callback else { return 0 };
            let names = [
                (PermissionRequestTypes::CAMERA_STREAM, "camera"),
                (PermissionRequestTypes::MIC_STREAM, "microphone"),
                (PermissionRequestTypes::CLIPBOARD, "clipboard"),
                (PermissionRequestTypes::GEOLOCATION, "geolocation"),
                (PermissionRequestTypes::NOTIFICATIONS, "notifications"),
                (PermissionRequestTypes::MIDI_SYSEX, "midi"),
                (PermissionRequestTypes::MULTIPLE_DOWNLOADS, "downloads"),
                (PermissionRequestTypes::POINTER_LOCK, "pointer"),
                (PermissionRequestTypes::KEYBOARD_LOCK, "keyboard"),
                (PermissionRequestTypes::STORAGE_ACCESS, "storage"),
                (PermissionRequestTypes::TOP_LEVEL_STORAGE_ACCESS, "storage"),
                (PermissionRequestTypes::FILE_SYSTEM_ACCESS, "files"),
            ];
            let mut rest = requested_permissions;
            let mut wants: Vec<String> = Vec::new();
            for (kind, name) in names {
                let raw: cef::sys::cef_permission_request_types_t = kind.into();
                let bit = raw as u32;
                if rest & bit != 0 {
                    rest &= !bit;
                    if !wants.iter().any(|known| known == name) {
                        wants.push(name.into());
                    }
                }
            }
            if rest != 0 || wants.is_empty() {
                callback.cont(PermissionRequestResult::DENY);
                return 1;
            }
            let request = pages::request(Request::Prompt(callback.clone(), prompt_id));
            permits::asked(request, self.page, text(requesting_origin), requested_permissions);
            say(News::Permission { page: self.page, request, site: text(requesting_origin), wants });
            1
        }

        fn on_dismiss_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            _result: PermissionRequestResult,
        ) {
            pages::forget_prompt(prompt_id);
        }
    }
}

wrap_dev_tools_message_observer! {
    pub struct Observer {
        page: PageId,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: c_int,
            _success: c_int,
            result: Option<&[u8]>,
        ) {
            if shield::script_is_in(self.page, message_id, result.unwrap_or_default()) {
                return;
            }
            say(News::Answered {
                page: self.page,
                question: message_id as u64,
                value: String::from_utf8_lossy(result.unwrap_or_default()).into_owned(),
            });
        }
    }
}
