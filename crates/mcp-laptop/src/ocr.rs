//! Text from pixels with Windows' built-in OCR (Windows.Media.Ocr, the languages installed in Windows; nothing to
//! download). Used by screen_text when an app exposes no text to UI Automation (canvas apps, images, games).

/// OCR of one window, drawn by the window itself (PrintWindow): other windows on top of it are never read.
/// Lines in reading order.
#[cfg(windows)]
pub fn window(hwnd: isize, r: [i32; 4]) -> Result<String, String> {
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    if w < 8 || h < 8 {
        return Err("the window is too small to read".into());
    }
    let pixels = capture(hwnd, w, h)?;
    // WinRT wants an initialised apartment: a fresh thread of our own
    std::thread::spawn(move || recognise(pixels, w, h)).join().map_err(|_| "OCR stopped unexpectedly".to_string())?
}

#[cfg(windows)]
fn capture(hwnd: isize, w: i32, h: i32) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = 2;
    // SAFETY: GDI objects are created, used and released here; the buffer is sized for w*h BGRA pixels.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp as _);
        let ok = PrintWindow(hwnd as _, mem, PW_RENDERFULLCONTENT) != 0;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h; // top-down
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(mem, bmp, 0, h as u32, buf.as_mut_ptr() as _, &mut info, DIB_RGB_COLORS);
        SelectObject(mem, old);
        DeleteObject(bmp as _);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        if !ok || lines == 0 {
            return Err("could not capture the window".into());
        }
        Ok(buf)
    }
}

#[cfg(windows)]
fn recognise(pixels: Vec<u8>, w: i32, h: i32) -> Result<String, String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    let e = |x: windows::core::Error| format!("OCR: {}", x.message());
    // SAFETY: initialises COM/WinRT for this thread only.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| "no OCR language is installed in Windows".to_string())?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(10_000) as i32;
    if w > max || h > max {
        return Err(format!("the window is larger than OCR can read ({max} px)"));
    }
    let writer = DataWriter::new().map_err(e)?;
    writer.WriteBytes(&pixels).map_err(e)?;
    let buffer = writer.DetachBuffer().map_err(e)?;
    let bitmap = SoftwareBitmap::Create(BitmapPixelFormat::Bgra8, w, h).map_err(e)?;
    bitmap.CopyFromBuffer(&buffer).map_err(e)?;
    let result = engine.RecognizeAsync(&bitmap).map_err(e)?.join().map_err(e)?;
    let mut out = String::new();
    for line in result.Lines().map_err(e)? {
        out.push_str(&line.Text().map_err(e)?.to_string());
        out.push('\n');
    }
    Ok(out.trim_end().to_string())
}

#[cfg(not(windows))]
pub fn window(_: isize, _: [i32; 4]) -> Result<String, String> {
    Err("OCR is only available on Windows".into())
}
