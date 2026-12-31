use std::collections::HashSet;

use adblock::cosmetic_filter_cache::ProceduralOrActionFilter;
use url::Url;

use crate::rules::Rules;

const LARGEST_REPORT: usize = 4 << 20;
const LONGEST_NAME: usize = 256;
const MOST_NAMES: usize = 20_000;

pub const COLLECT_NAMES: &str = "(()=>{const key=Symbol.for('names');let s=document[key];if(!s){s={c:new Set,i:new Set,known:new Set};const add=(to,sign,n)=>{const w=sign+n;if(n&&s.known.size<20000&&!s.known.has(w)){s.known.add(w);to.add(n)}};const take=e=>{for(const n of (e.getAttribute('class')||'').split(/\\s+/))add(s.c,'.',n);add(s.i,'#',e.getAttribute('id'))};const all=r=>{if(r.nodeType===1)take(r);if(r.querySelectorAll)for(const e of r.querySelectorAll('[class],[id]'))take(e)};all(document);new MutationObserver(l=>{for(const m of l)if(m.type==='attributes')take(m.target);else m.addedNodes.forEach(all)}).observe(document,{subtree:true,childList:true,attributes:true,attributeFilter:['class','id']});Object.defineProperty(document,key,{value:s})}const found=JSON.stringify([[...s.c],[...s.i]]);s.c.clear();s.i.clear();return found})()";

const GLOBALS: &str = "const scriptletGlobals=Object.create({has(k){return Object.hasOwn(this,k)},get(k){return this[k]},set(k,v){this[k]=v;return this}});";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cosmetics {
    pub css: String,
    pub script: String,
    pub wants_names: bool,
    exceptions: HashSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub classes: Vec<String>,
    pub ids: Vec<String>,
}

impl Names {
    pub fn read(collected: &str) -> Option<Self> {
        if collected.len() > LARGEST_REPORT {
            return None;
        }
        let (classes, ids) = serde_json::from_str(collected).ok()?;
        let few = |names: Vec<String>| names.into_iter().filter(|name| name.len() <= LONGEST_NAME).take(MOST_NAMES).collect();
        Some(Self { classes: few(classes), ids: few(ids) })
    }
}

pub fn style_script(css: &str) -> String {
    let css = serde_json::Value::from(css);
    format!("{{const s=new CSSStyleSheet();s.replaceSync({css});document.adoptedStyleSheets=[...document.adoptedStyleSheets,s]}}")
}

fn hiding(selectors: impl IntoIterator<Item = String>) -> String {
    let mut selectors: Vec<String> = selectors.into_iter().collect();
    selectors.sort_unstable();
    selectors.iter().flat_map(|selector| [selector, "{display:none!important}\n"]).collect()
}

fn styled(action: &str) -> Option<String> {
    let (selector, style) = serde_json::from_str::<ProceduralOrActionFilter>(action).ok()?.as_css()?;
    (!style.contains(['{', '}'])).then(|| format!("{selector}{{{style}}}\n"))
}

fn guarded(script: &str, host: &str) -> String {
    if script.is_empty() {
        return String::new();
    }
    let host = serde_json::Value::from(host);
    format!("(()=>{{if(location.hostname!=={host})return;{GLOBALS}\n{script}}})();")
}

impl Rules {
    pub(crate) fn cosmetics(&self, url: &Url) -> Cosmetics {
        let found = self.engine.url_cosmetic_resources(url.as_str());
        let mut styles: Vec<String> = found.procedural_actions.iter().filter_map(|action| styled(action)).collect();
        styles.sort_unstable();
        Cosmetics {
            css: hiding(found.hide_selectors) + &styles.concat(),
            script: guarded(&found.injected_script, url.host_str().unwrap_or_default()),
            wants_names: !found.generichide,
            exceptions: found.exceptions,
        }
    }

    pub(crate) fn css_for_names(&self, cosmetics: &Cosmetics, names: &Names) -> String {
        if !cosmetics.wants_names {
            return String::new();
        }
        hiding(self.engine.hidden_class_id_selectors(&names.classes, &names.ids, &cosmetics.exceptions))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::readable_resources;

    const SCRIPTLETS: &str = r#"[
        {"name":"set.js","kind":{"mime":"application/javascript"},"content":"ZnVuY3Rpb24gc2V0KG5hbWUsIHZhbHVlKSB7IHdpbmRvd1tuYW1lXSA9IHZhbHVlOyB9"},
        {"name":"trusted-set.js","kind":{"mime":"application/javascript"},"permission":1,"content":"ZnVuY3Rpb24gdHJ1c3RlZFNldCgpIHt9"}
    ]"#;

    fn rules(text: &str) -> Rules {
        let mut rules = Rules::from_text(text);
        rules.engine.use_resources(readable_resources(SCRIPTLETS.as_bytes()));
        rules
    }

    fn on(rules: &Rules, url: &str) -> Cosmetics {
        rules.cosmetics(&Url::parse(url).unwrap())
    }

    #[test]
    fn elements_are_hidden_by_plain_css() {
        let rules = rules(
            "##div[data-ad]\n##.generic-ad\n###ad-id\n##.fine\nnews.example##.promo:has(> a)\nnews.example##.wide:style(width: 0 !important)\n\
             news.example##.x:has-text(Ad)\nnews.example##.y:style(} body { color: red)\nnews.example##.z{} body\nnews.example#@#.fine\nother.example##.other",
        );
        let found = on(&rules, "https://www.news.example/a");
        assert_eq!(found.css, ".promo:has(> a){display:none!important}\ndiv[data-ad]{display:none!important}\n.wide{width: 0 !important}\n");
        assert_eq!(found.script, "");
        let names = Names::read(r#"[["generic-ad","fine","other"],["ad-id"]]"#).unwrap();
        assert_eq!(rules.css_for_names(&found, &names), "#ad-id{display:none!important}\n.generic-ad{display:none!important}\n");
        let elsewhere = on(&rules, "https://elsewhere.example/");
        assert!(rules.css_for_names(&elsewhere, &names).contains(".fine{"));
    }

    #[test]
    fn a_site_can_be_spared_from_common_rules() {
        let rules = rules("##.generic-ad\n##div[data-ad]\n@@||calm.example^$generichide");
        let found = on(&rules, "https://calm.example/");
        assert!(!found.wants_names && found.css.is_empty());
        let names = Names { classes: vec!["generic-ad".into()], ids: Vec::new() };
        assert_eq!(rules.css_for_names(&found, &names), "");
    }

    #[test]
    fn scripts_run_only_where_they_belong() {
        let rules = rules("news.example##+js(set, a\"b, 1)\nnews.example##+js(trusted-set)\nnews.example##+js(gone)");
        let script = on(&rules, "https://news.example/").script;
        assert!(script.starts_with(r#"(()=>{if(location.hostname!=="news.example")return;"#));
        assert!(script.contains(r#"set("a\"b", "1")"#) && script.contains("trustedSet()"));
        assert_eq!(on(&rules, "https://other.example/").script, "");
    }

    #[test]
    fn what_a_page_reports_is_checked() {
        for wrong in ["", "null", "[]", "[1,2]", r#"{"classes":[]}"#, r#"[["a"],[1]]"#, r#"[["a"]]"#, &"[".repeat(100_000), &" ".repeat(LARGEST_REPORT + 1)] {
            assert_eq!(Names::read(wrong), None);
        }
        let many = serde_json::json!([vec!["a"; MOST_NAMES + 5], ["b".repeat(LONGEST_NAME + 1), "c".to_owned()]]).to_string();
        let names = Names::read(&many).unwrap();
        assert_eq!((names.classes.len(), names.ids), (MOST_NAMES, vec!["c".to_owned()]));
    }
}
