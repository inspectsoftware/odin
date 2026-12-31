use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIResource;
use windows::core::Interface;

static MADE: AtomicU64 = AtomicU64::new(0);
const SLOTS: usize = 3;
const PATIENCE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub struct Ready {
    pub period: u32,
    pub slot: u32,
    pub stamp: u64,
    pub texture: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone)]
pub struct Card {
    device: ID3D11Device1,
    context: ID3D11DeviceContext,
}

impl Card {
    pub fn new() -> windows::core::Result<Self> {
        Self::of(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Self::of(D3D_DRIVER_TYPE_WARP))
    }

    fn of(kind: D3D_DRIVER_TYPE) -> windows::core::Result<Self> {
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device: ID3D11Device = device.ok_or_else(windows::core::Error::empty)?;
        Ok(Self { device: device.cast()?, context: context.ok_or_else(windows::core::Error::empty)? })
    }

    fn texture(&self, width: u32, height: u32, shared: bool) -> windows::core::Result<ID3D11Texture2D> {
        let shape = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: if shared { D3D11_RESOURCE_MISC_SHARED.0 as u32 } else { 0 },
        };
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(&shape, None, Some(&mut texture))? };
        texture.ok_or_else(windows::core::Error::empty)
    }

    fn finish(&self) -> windows::core::Result<()> {
        unsafe {
            let shape = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
            let mut query = None;
            self.device.CreateQuery(&shape, Some(&mut query))?;
            let query: ID3D11Query = query.ok_or_else(windows::core::Error::empty)?;
            self.context.End(&query);
            self.context.Flush();
            let start = Instant::now();
            let mut turns = 0u32;
            loop {
                let mut done = windows::core::BOOL(0);
                self.context.GetData(&query, Some((&raw mut done).cast()), 4, 0)?;
                if done.as_bool() || start.elapsed() > PATIENCE {
                    return Ok(());
                }
                turns += 1;
                if turns < 50 {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }
}

struct Slot {
    texture: ID3D11Texture2D,
    stamp: u64,
    handle: u64,
    width: u32,
    height: u32,
    lent: bool,
}

struct Layer {
    texture: ID3D11Texture2D,
    width: u32,
    height: u32,
}

#[derive(Default)]
pub struct Frames {
    period: u32,
    slots: Vec<Option<Slot>>,
    whole: Option<Layer>,
    whole_is_last: bool,
    popup: Option<Layer>,
    popup_area: Option<Area>,
    waiting: bool,
}

pub enum Source<'a> {
    Handle(*mut std::ffi::c_void, Area),
    Pixels(&'a [u8], u32, u32),
}

impl Frames {
    pub fn popup_shown(&mut self, shown: bool) {
        if shown {
            self.popup_area = Some(Area::default());
        } else {
            self.popup_area = None;
            self.popup = None;
            self.waiting |= self.whole_is_last;
        }
    }

    pub fn popup_moved(&mut self, area: Area) {
        self.popup_area = Some(area);
    }

    pub fn returned(&mut self, slot: u32, stamp: u64) {
        if let Some(Some(slot)) = self.slots.get_mut(slot as usize)
            && slot.stamp == stamp
        {
            slot.lent = false;
        }
    }

    pub fn begin(&mut self, period: u32) {
        self.period = period;
        for slot in self.slots.iter_mut().flatten() {
            slot.lent = false;
            slot.stamp = MADE.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn start_over(&mut self) {
        *self = Self { period: self.period, ..Self::default() };
    }

    pub fn painted(&mut self, card: &Card, source: Source, popup: bool) -> windows::core::Result<Option<Ready>> {
        let (width, height) = match &source {
            Source::Handle(_, area) => (area.width, area.height),
            Source::Pixels(_, width, height) => (*width, *height),
        };
        if width == 0 || height == 0 {
            return Ok(None);
        }
        if popup {
            let layer = fitting(&mut self.popup, card, width, height)?;
            put(card, &source, &layer)?;
            card.finish()?;
            self.waiting = true;
            return self.pending(card);
        }
        if self.popup_area.is_none()
            && let Some(slot) = self.free(card, width, height)?
        {
            let texture = self.slots[slot].as_ref().map(|slot| slot.texture.clone()).ok_or_else(windows::core::Error::empty)?;
            put(card, &source, &texture)?;
            card.finish()?;
            self.whole_is_last = false;
            self.waiting = false;
            return Ok(self.lend(slot));
        }
        let layer = fitting(&mut self.whole, card, width, height)?;
        put(card, &source, &layer)?;
        card.finish()?;
        self.whole_is_last = true;
        self.waiting = true;
        self.pending(card)
    }

    pub fn pending(&mut self, card: &Card) -> windows::core::Result<Option<Ready>> {
        if !self.waiting || !self.whole_is_last {
            return Ok(None);
        }
        let Some(Layer { texture: whole, width, height }) = &self.whole else { return Ok(None) };
        let (whole, width, height) = (whole.clone(), *width, *height);
        let Some(slot) = self.free(card, width, height)? else { return Ok(None) };
        let target = self.slots[slot].as_ref().map(|slot| slot.texture.clone()).ok_or_else(windows::core::Error::empty)?;
        unsafe {
            card.context.CopyResource(&target, &whole);
            if let (Some(area), Some(popup)) = (self.popup_area, &self.popup) {
                let left = area.x.max(0) as u32;
                let top = area.y.max(0) as u32;
                let skip = ((-area.x).max(0) as u32, (-area.y).max(0) as u32);
                let right = popup.width.min(skip.0 + width.saturating_sub(left));
                let bottom = popup.height.min(skip.1 + height.saturating_sub(top));
                if right > skip.0 && bottom > skip.1 {
                    let part = D3D11_BOX { left: skip.0, top: skip.1, front: 0, right, bottom, back: 1 };
                    card.context.CopySubresourceRegion(&target, 0, left, top, 0, &popup.texture, 0, Some(&part));
                }
            }
        }
        card.finish()?;
        self.waiting = false;
        Ok(self.lend(slot))
    }

    fn lend(&mut self, slot: usize) -> Option<Ready> {
        let place = self.slots.get_mut(slot)?.as_mut()?;
        place.lent = true;
        Some(Ready { period: self.period, slot: slot as u32, stamp: place.stamp, texture: place.handle, width: place.width, height: place.height })
    }

    fn free(&mut self, card: &Card, width: u32, height: u32) -> windows::core::Result<Option<usize>> {
        self.slots.resize_with(SLOTS, || None);
        let Some(index) = self.slots.iter().position(|slot| slot.as_ref().is_none_or(|slot| !slot.lent)) else {
            return Ok(None);
        };
        let fits = self.slots[index].as_ref().is_some_and(|slot| slot.width == width && slot.height == height);
        if !fits {
            let texture = card.texture(width, height, true)?;
            let handle = unsafe { texture.cast::<IDXGIResource>()?.GetSharedHandle()? };
            let stamp = MADE.fetch_add(1, Ordering::Relaxed);
            self.slots[index] = Some(Slot { texture, stamp, handle: handle.0 as u64, width, height, lent: false });
        }
        Ok(Some(index))
    }
}

fn fitting(layer: &mut Option<Layer>, card: &Card, width: u32, height: u32) -> windows::core::Result<ID3D11Texture2D> {
    if let Some(layer) = layer.as_ref().filter(|layer| layer.width == width && layer.height == height) {
        return Ok(layer.texture.clone());
    }
    let texture = card.texture(width, height, false)?;
    *layer = Some(Layer { texture: texture.clone(), width, height });
    Ok(texture)
}

fn put(card: &Card, source: &Source, target: &ID3D11Texture2D) -> windows::core::Result<()> {
    unsafe {
        match source {
            Source::Handle(handle, area) => {
                let picture: ID3D11Texture2D = card.device.OpenSharedResource1(HANDLE(*handle))?;
                let mut shape = D3D11_TEXTURE2D_DESC::default();
                picture.GetDesc(&mut shape);
                if shape.Format != DXGI_FORMAT_B8G8R8A8_UNORM && shape.Format != DXGI_FORMAT(90) {
                    return Err(windows::core::Error::empty());
                }
                let part = D3D11_BOX {
                    left: area.x.max(0) as u32,
                    top: area.y.max(0) as u32,
                    front: 0,
                    right: (area.x.max(0) as u32 + area.width).min(shape.Width),
                    bottom: (area.y.max(0) as u32 + area.height).min(shape.Height),
                    back: 1,
                };
                card.context.CopySubresourceRegion(target, 0, 0, 0, 0, &picture, 0, Some(&part));
            }
            Source::Pixels(pixels, width, height) => {
                if pixels.len() < (*width as usize) * (*height as usize) * 4 {
                    return Err(windows::core::Error::empty());
                }
                card.context.UpdateSubresource(target, 0, None, pixels.as_ptr().cast(), width * 4, 0);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(card: &Card, handle: u64, width: u32, height: u32) -> Vec<u8> {
        unsafe {
            let mut texture: Option<ID3D11Texture2D> = None;
            card.device.OpenSharedResource(HANDLE(handle as *mut _), &mut texture).unwrap();
            let texture = texture.unwrap();
            let mut shape = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut shape);
            shape.Usage = D3D11_USAGE_STAGING;
            shape.BindFlags = 0;
            shape.MiscFlags = 0;
            shape.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut copy = None;
            card.device.CreateTexture2D(&shape, None, Some(&mut copy)).unwrap();
            let copy: ID3D11Texture2D = copy.unwrap();
            card.context.CopyResource(&copy, &texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            card.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let mut out = Vec::new();
            for row in 0..height as usize {
                let start = (map.pData as *const u8).add(row * map.RowPitch as usize);
                out.extend_from_slice(std::slice::from_raw_parts(start, width as usize * 4));
            }
            card.context.Unmap(&copy, 0);
            out
        }
    }

    #[test]
    fn the_last_picture_is_never_lost() {
        let (card, reader) = (Card::new().unwrap(), Card::new().unwrap());
        let mut frames = Frames::default();
        let picture = |shade: u8| vec![shade; 8 * 4 * 4];
        let mut lent = Vec::new();
        for shade in 1..=3 {
            let ready = frames.painted(&card, Source::Pixels(&picture(shade), 8, 4), false).unwrap().unwrap();
            lent.push(ready.stamp);
            assert_eq!(read(&reader, ready.texture, 8, 4), picture(shade));
        }
        assert!(frames.painted(&card, Source::Pixels(&picture(4), 8, 4), false).unwrap().is_none());
        assert!(frames.painted(&card, Source::Pixels(&picture(5), 8, 4), false).unwrap().is_none());
        frames.returned(1, u64::MAX);
        assert!(frames.pending(&card).unwrap().is_none());
        frames.returned(1, lent[1]);
        let ready = frames.pending(&card).unwrap().unwrap();
        assert_eq!(ready.slot, 1);
        assert_eq!(read(&reader, ready.texture, 8, 4), picture(5));
        assert!(frames.pending(&card).unwrap().is_none());
    }

    #[test]
    fn pictures_of_an_earlier_showing_free_nothing() {
        let card = Card::new().unwrap();
        let mut frames = Frames::default();
        let paint = |frames: &mut Frames| frames.painted(&card, Source::Pixels(&[1; 8 * 4 * 4], 8, 4), false).unwrap();
        let old = paint(&mut frames).unwrap();
        frames.begin(1);
        for _ in 0..3 {
            let ready = paint(&mut frames).unwrap();
            assert_eq!(ready.period, 1);
        }
        frames.returned(old.slot, old.stamp);
        assert!(paint(&mut frames).is_none());
    }

    #[test]
    fn a_list_is_drawn_over_the_page() {
        let (card, reader) = (Card::new().unwrap(), Card::new().unwrap());
        let mut frames = Frames::default();
        frames.popup_shown(true);
        frames.popup_moved(Area { x: 6, y: -1, width: 4, height: 2 });
        frames.painted(&card, Source::Pixels(&[10; 8 * 4 * 4], 8, 4), false).unwrap().unwrap();
        let ready = frames.painted(&card, Source::Pixels(&[200; 4 * 2 * 4], 4, 2), true).unwrap().unwrap();
        let seen = read(&reader, ready.texture, 8, 4);
        assert_eq!(&seen[..6 * 4], &[10; 24]);
        assert_eq!(&seen[6 * 4..8 * 4], &[200; 8]);
        assert_eq!(&seen[8 * 4..], &[10; 96]);
        frames.popup_shown(false);
        let ready = frames.pending(&card).unwrap().unwrap();
        assert_eq!(read(&reader, ready.texture, 8, 4), vec![10; 128]);
    }
}
