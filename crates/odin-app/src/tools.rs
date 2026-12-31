use egui::Color32;
use odin_lang::{t, tf};
use url::Url;

use crate::address;
use crate::browser::{Browser, Page};
use crate::keys::Command;
use crate::web::Web;

const SOURCE: &str = "(() => {
    const kind = document.doctype ? new XMLSerializer().serializeToString(document.doctype) + '\\n' : '';
    return kind + document.documentElement.outerHTML;
})()";

fn css(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

impl Browser {
    pub fn run_tools(&mut self, command: Command) -> bool {
        match command {
            Command::Print => self.print(),
            Command::Source => self.show_source(),
            Command::Devtools => self.tell_user(t("Odin has no developer tools yet.").to_owned()),
            _ => return false,
        }
        true
    }

    fn print(&mut self) {
        match self.view() {
            Some(Web::Chromium(_)) if self.test => {}
            Some(view @ Web::Chromium(_)) => view.run("window.print()"),
            Some(Web::Gungnir(_)) => {
                self.tell_user(t("Odin’s own engine cannot print yet. Open this page with Chromium to print it.").to_owned());
            }
            None => {}
        }
    }

    fn show_source(&mut self) {
        if self.view().is_none() {
            return;
        }
        self.close_find();
        let (id, name) = (self.tab().id, address::short(&self.tab().url));
        self.ask_page(self.active, SOURCE, move |browser, text| {
            let Some(text) = text else {
                browser.tell_user(t("The source of this page could not be read.").to_owned());
                return;
            };
            let (Some(index), Ok(empty)) = (browser.place(id), Url::parse("about:blank")) else {
                return;
            };
            let look = browser.look;
            let style = format!(
                "html{{background:{};color:{};color-scheme:{}}}body{{margin:20px 24px}}p{{font:13px sans-serif;color:{};margin:0 0 16px}}pre{{font:13px/1.5 Consolas,monospace;margin:0;white-space:pre-wrap;overflow-wrap:anywhere}}",
                css(look.base),
                css(look.ink),
                if look.dark { "dark" } else { "light" },
                css(look.quiet),
            );
            let code = format!(
                "(() => {{
                    if (document.querySelector('pre')) return;
                    const add = (place, kind, text) => {{ const made = document.createElement(kind); made.textContent = text; place.append(made); }};
                    document.title = {};
                    add(document.head, 'style', {});
                    add(document.body, 'p', {});
                    add(document.body, 'pre', {});
                }})()",
                quoted(&tf("Source of {address}", &[("address", &name)])),
                quoted(&style),
                quoted(t("This is the page as it is now, after its scripts have run.")),
                quoted(&text),
            );
            let tab = browser.blank(Page::Web);
            let source = tab.id;
            let place = browser.put_beside(index, tab, false);
            browser.features.asks.sources.insert(source, code);
            browser.open_view(place, empty, false);
            browser.select(place);
        });
    }

    pub fn fill_source(&mut self, index: usize) {
        let tab = &self.tabs[index];
        if let Some(code) = self.features.asks.sources.get(&tab.id)
            && let Some(view) = &tab.view
        {
            if tab.committed && tab.url != "about:blank" {
                self.features.asks.sources.remove(&self.tabs[index].id);
            } else {
                view.run(code);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_goes_into_the_page_as_text() {
        assert_eq!(quoted("</pre><script>\"x\\\n"), "\"</pre><script>\\\"x\\\\\\n\"");
        assert_eq!(css(Color32::from_rgb(1, 171, 255)), "#01abff");
    }
}
