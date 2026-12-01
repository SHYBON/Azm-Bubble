use base64::Engine as _;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    GetDeviceCaps, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, CAPTUREBLT, DIB_RGB_COLORS,
    HORZRES, SRCCOPY, VERTRES,
};

const MAX_BASE64: usize = 7_000_000;

/// Grabs the primary screen locally and returns a PNG data URL plus its size.
pub fn capture(max_width: u32) -> Result<(String, u32, u32), String> {
    let (raw, w, h) = unsafe { grab()? };
    let (rgba, nw, nh) = fit(&raw, w, h, max_width.max(320));

    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, nw, nh);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        let mut writer = enc.write_header().map_err(|_| "azm-png")?;
        writer.write_image_data(&rgba).map_err(|_| "azm-png")?;
    }

    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    if b64.len() > MAX_BASE64 {
        return Err("azm-capture-too-big".into());
    }
    Ok((format!("data:image/png;base64,{b64}"), nw, nh))
}

unsafe fn grab() -> Result<(Vec<u8>, u32, u32), String> {
    let screen = GetDC(Some(HWND::default()));
    if screen.is_invalid() {
        return Err("azm-capture-dc".into());
    }
    let w = GetDeviceCaps(Some(screen), HORZRES).max(1) as u32;
    let h = GetDeviceCaps(Some(screen), VERTRES).max(1) as u32;
    let mem = CreateCompatibleDC(Some(screen));
    let bmp = CreateCompatibleBitmap(screen, w as i32, h as i32);
    let previous = SelectObject(mem, bmp.into());

    let blt = BitBlt(
        mem,
        0,
        0,
        w as i32,
        h as i32,
        Some(screen),
        0,
        0,
        SRCCOPY | CAPTUREBLT,
    );

    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buffer = vec![0u8; (w as usize) * (h as usize) * 4];
    let lines = GetDIBits(
        mem,
        bmp,
        0,
        h,
        Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
        &mut info,
        DIB_RGB_COLORS,
    );

    SelectObject(mem, previous);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    ReleaseDC(Some(HWND::default()), screen);

    blt.map_err(|_| "azm-capture-blt")?;
    if lines <= 0 {
        return Err("azm-capture-bits".into());
    }

    // BGRA -> RGBA; GDI leaves alpha at 0 and every vision model reads it as invisible.
    for px in buffer.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
    Ok((buffer, w, h))
}

fn fit(src: &[u8], w: u32, h: u32, max_width: u32) -> (Vec<u8>, u32, u32) {
    if w <= max_width {
        return (src.to_vec(), w, h);
    }
    let nw = max_width;
    let nh = ((h as u64 * nw as u64) / w as u64).max(1) as u32;
    let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
    for y in 0..nh {
        let y0 = (y as u64 * h as u64 / nh as u64) as u32;
        let y1 = (((y + 1) as u64 * h as u64 / nh as u64).max(y0 as u64 + 1)) as u32;
        for x in 0..nw {
            let x0 = (x as u64 * w as u64 / nw as u64) as u32;
            let x1 = (((x + 1) as u64 * w as u64 / nw as u64).max(x0 as u64 + 1)) as u32;
            let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1.min(h) {
                for sx in x0..x1.min(w) {
                    let at = ((sy as usize * w as usize) + sx as usize) * 4;
                    if at + 3 >= src.len() {
                        continue;
                    }
                    r += src[at] as u64;
                    g += src[at + 1] as u64;
                    b += src[at + 2] as u64;
                    n += 1;
                }
            }
            let n = n.max(1);
            let at = ((y as usize * nw as usize) + x as usize) * 4;
            out[at] = (r / n) as u8;
            out[at + 1] = (g / n) as u8;
            out[at + 2] = (b / n) as u8;
            out[at + 3] = 255;
        }
    }
    (out, nw, nh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_keeps_red_in_the_red_slot() {
        let w = 4;
        let h = 4;
        let mut src = vec![0u8; (w * h * 4) as usize];
        for px in src.chunks_exact_mut(4) {
            px[0] = 200; // R
            px[1] = 100; // G
            px[2] = 20; // B
            px[3] = 255;
        }
        let (out, nw, nh) = fit(&src, w, h, 2);
        assert_eq!((nw, nh), (2, 2));
        assert_eq!(&out[..4], &[200, 100, 20, 255], "channels must not swap");
    }

    #[test]
    fn passthrough_when_already_small() {
        let src = vec![7u8; 4 * 4];
        let (out, w, h) = fit(&src, 2, 2, 1400);
        assert_eq!((w, h), (2, 2));
        assert_eq!(out, src);
    }

    #[test]
    fn png_roundtrip_fits_the_cap() {
        let (url, w, h) = capture(1400).expect("a desktop screen grab");
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(w >= 320 && h > 0);
        assert!(url.len() <= MAX_BASE64 + 24);
    }

    #[test]
    fn tiny_width_floor_still_produces_an_image() {
        let (url, w, _) = capture(1).expect("clamped to the 320px floor");
        assert!(w >= 320);
        assert!(url.len() > 100);
    }
}
