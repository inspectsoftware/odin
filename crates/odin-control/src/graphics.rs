use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

const MICROSOFT: u32 = 0x1414;
const MOST_CARDS: u32 = 16;

pub fn cards() -> Vec<String> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
    (0..MOST_CARDS)
        .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
        .filter_map(|adapter| unsafe { adapter.GetDesc1() }.ok())
        .filter(|about| about.VendorId != MICROSOFT)
        .map(|about| {
            let end = about.Description.iter().position(|unit| *unit == 0).unwrap_or(about.Description.len());
            String::from_utf16_lossy(&about.Description[..end]).trim().to_owned()
        })
        .filter(|name| !name.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn cards_have_clean_names() {
        assert!(super::cards().iter().all(|name| !name.is_empty() && !name.contains('\0')));
    }
}
