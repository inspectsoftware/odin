use std::time::Duration;

use crate::pages::Page;

pub const PATIENCE: Duration = Duration::from_millis(1500);
pub const PATIENCE_WITH_NEIGHBOURS: Duration = Duration::from_secs(3);

pub fn neighbour(pages: &[Page], closed: &Page) -> Option<u64> {
    pages.iter().find(|page| page.id != closed.id && page.process == closed.process && !page.inspected).map(|page| page.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_neighbour_shares_the_process() {
        let page = |id, process| Page { id, process, ..Page::default() };
        let pages = [page(1, 7), page(2, 8), Page { inspected: true, ..page(3, 7) }, page(4, 7)];
        assert_eq!(neighbour(&pages, &pages[0]), Some(4));
        assert_eq!(neighbour(&pages, &pages[1]), None);
    }
}
