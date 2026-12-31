use odin_link::{Edit, Order, Size};
use servo::{ClipboardAction, Cursor, InputEvent, Modifiers, WebView, WebViewId};
use url::Url;
use winit::dpi::PhysicalSize;
use winit::window::CursorIcon;

use crate::chromium::Page;

const SELECT_ALL: &str = "(() => {
    const at = document.activeElement;
    if (typeof at?.select === 'function') at.select();
    else getSelection()?.selectAllChildren(at?.isContentEditable ? at : document.body);
})()";

pub enum Web {
    Gungnir(WebView),
    Chromium(Page),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebId {
    Gungnir(WebViewId),
    Chromium(u64),
}

impl Web {
    pub fn id(&self) -> WebId {
        match self {
            Self::Gungnir(view) => WebId::Gungnir(view.id()),
            Self::Chromium(page) => WebId::Chromium(page.id),
        }
    }

    pub fn gungnir(&self) -> Option<&WebView> {
        match self {
            Self::Gungnir(view) => Some(view),
            Self::Chromium(_) => None,
        }
    }

    pub fn chromium(&self) -> Option<&Page> {
        match self {
            Self::Gungnir(_) => None,
            Self::Chromium(page) => Some(page),
        }
    }

    pub fn load(&self, url: Url) {
        match self {
            Self::Gungnir(view) => view.load(url),
            Self::Chromium(page) => page.tell(Order::Load { page: page.id, url: url.into() }),
        }
    }

    pub fn reload(&self, afresh: bool) {
        match self {
            Self::Gungnir(view) => view.reload(),
            Self::Chromium(page) => page.tell(Order::Reload { page: page.id, afresh }),
        }
    }

    pub fn can_go_back(&self) -> bool {
        match self {
            Self::Gungnir(view) => view.can_go_back(),
            Self::Chromium(page) => page.back.get(),
        }
    }

    pub fn can_go_forward(&self) -> bool {
        match self {
            Self::Gungnir(view) => view.can_go_forward(),
            Self::Chromium(page) => page.forward.get(),
        }
    }

    pub fn go_back(&self) {
        match self {
            Self::Gungnir(view) => {
                view.go_back(1);
            }
            Self::Chromium(page) => page.tell(Order::Back { page: page.id }),
        }
    }

    pub fn go_forward(&self) {
        match self {
            Self::Gungnir(view) => {
                view.go_forward(1);
            }
            Self::Chromium(page) => page.tell(Order::Forward { page: page.id }),
        }
    }

    pub fn fits(&self, size: PhysicalSize<u32>) -> bool {
        let own = match self {
            Self::Gungnir(view) => (view.size().width as u32, view.size().height as u32),
            Self::Chromium(page) => (page.size().width, page.size().height),
        };
        own == (size.width, size.height)
    }

    pub fn resize(&self, size: PhysicalSize<u32>, scale: f32) {
        match self {
            Self::Gungnir(view) => view.resize(size),
            Self::Chromium(page) => page.resize(Size { width: size.width, height: size.height, scale }),
        }
    }

    pub fn set_scale(&self, scale: f32) {
        match self {
            Self::Gungnir(view) => view.set_hidpi_scale_factor(euclid::Scale::new(scale)),
            Self::Chromium(page) => page.resize(Size { scale, ..page.size() }),
        }
    }

    pub fn show(&self) {
        match self {
            Self::Gungnir(view) => view.show(),
            Self::Chromium(page) => page.show(true),
        }
    }

    pub fn hide(&self) {
        match self {
            Self::Gungnir(view) => view.hide(),
            Self::Chromium(page) => page.show(false),
        }
    }

    pub fn set_focused(&self, focused: bool) {
        match self {
            Self::Gungnir(view) => view.set_focused(focused),
            Self::Chromium(page) => page.focus(focused),
        }
    }

    pub fn set_zoom(&self, zoom: f32) {
        match self {
            Self::Gungnir(view) => view.set_page_zoom(zoom),
            Self::Chromium(page) => page.tell(Order::Zoom { page: page.id, factor: zoom.into() }),
        }
    }

    pub fn mute(&self, muted: bool) {
        if let Self::Chromium(page) = self {
            page.tell(Order::Mute { page: page.id, muted });
        }
    }

    pub fn exit_fullscreen(&self) {
        match self {
            Self::Gungnir(view) => view.exit_fullscreen(),
            Self::Chromium(page) => page.tell(Order::LeaveFullscreen { page: page.id }),
        }
    }

    pub fn run(&self, code: &str) {
        match self {
            Self::Gungnir(view) => view.evaluate_javascript(code, |_| {}),
            Self::Chromium(page) => page.tell(Order::Script { page: page.id, code: code.to_owned() }),
        }
    }

    pub fn stop(&self) {
        match self {
            Self::Gungnir(view) => view.evaluate_javascript("window.stop()", |_| {}),
            Self::Chromium(page) => page.tell(Order::Stop { page: page.id }),
        }
    }

    pub fn cursor(&self) -> Option<CursorIcon> {
        match self {
            Self::Gungnir(view) => (view.cursor() != Cursor::None).then(|| cursor_icon(view.cursor())),
            Self::Chromium(page) => {
                let name = page.cursor.borrow();
                (*name != "none").then(|| name.parse().unwrap_or_default())
            }
        }
    }

    pub fn tell(&self, event: InputEvent, held: Modifiers) {
        match self {
            Self::Gungnir(view) => {
                view.notify_input_event(event);
            }
            Self::Chromium(page) => page.input(event, held),
        }
    }

    pub fn edit(&self, edit: Edit) {
        match self {
            Self::Gungnir(view) => {
                let action = match edit {
                    Edit::Copy => ClipboardAction::Copy,
                    Edit::Cut => ClipboardAction::Cut,
                    Edit::Paste | Edit::PastePlain => ClipboardAction::Paste,
                    Edit::SelectAll => return view.evaluate_javascript(SELECT_ALL, |_| {}),
                    Edit::Undo => return view.evaluate_javascript("document.execCommand('undo')", |_| {}),
                    Edit::Redo => return view.evaluate_javascript("document.execCommand('redo')", |_| {}),
                    Edit::Delete => return view.evaluate_javascript("document.execCommand('delete')", |_| {}),
                };
                view.notify_input_event(InputEvent::EditingAction(action));
            }
            Self::Chromium(page) => page.edit(edit),
        }
    }
}

fn cursor_icon(cursor: Cursor) -> CursorIcon {
    match cursor {
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
        Cursor::Default | Cursor::None => CursorIcon::Default,
    }
}
