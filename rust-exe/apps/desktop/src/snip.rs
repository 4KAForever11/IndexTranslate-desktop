use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use std::ptr::null_mut;
use windows_sys::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*};

slint::slint! {
 #[edition="1.19"]
 export component Selector inherits Window {
   no-frame:true; always-on-top:true; background:#00000022;
   callback finish(float,float,float,float);
   callback cancel();
   forward-focus:keys;
   keys:=FocusScope { key-pressed(e)=>{ if e.text==Key.Escape { root.cancel(); return accept; } return reject; } }
   touch:=TouchArea {
      mouse-cursor:crosshair;
      pointer-event(e)=>{
        if e.button==PointerEventButton.right {root.cancel();}
        if e.kind==PointerEventKind.up && e.button==PointerEventButton.left {
            root.finish(self.pressed-x/1px,self.pressed-y/1px,self.mouse-x/1px,self.mouse-y/1px);
        }
      }
   }
   if touch.pressed: Rectangle {
      x:min(touch.pressed-x,touch.mouse-x);y:min(touch.pressed-y,touch.mouse-y);
      width:abs(touch.pressed-x - touch.mouse-x);height:abs(touch.pressed-y - touch.mouse-y);
      border-color:#008cef; border-width:2px;
   }
 }
}

pub fn select(ui: &super::Desktop) -> Result<(), slint::PlatformError> {
    let picker = Selector::new()?;
    // SAFETY: these metrics describe the physical bounds of the virtual desktop.
    let (x, y, w, h) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    picker.window().set_position(PhysicalPosition::new(x, y));
    picker
        .window()
        .set_size(PhysicalSize::new(w as u32, h as u32));
    let weak = picker.as_weak();
    picker.on_cancel(move || {
        if let Some(p) = weak.upgrade() {
            let _ = p.hide();
        }
    });
    let weak = picker.as_weak();
    let main = ui.as_weak();
    picker.on_finish(move |a, b, c, d| {
        let Some(p) = weak.upgrade() else { return };
        let origin = p.window().position();
        let scale = p.window().scale_factor();
        let _ = p.hide();
        let rect = [
            origin.x + (a.min(c) * scale).round() as i32,
            origin.y + (b.min(d) * scale).round() as i32,
            ((a - c).abs() * scale).round() as i32,
            ((b - d).abs() * scale).round() as i32,
        ];
        if rect[2] < 4 || rect[3] < 4 {
            return;
        }
        if let Some(ui) = main.upgrade() {
            ui.set_patch_x(rect[0]);
            ui.set_patch_y(rect[1]);
            ui.set_patch_w(rect[2]);
            ui.set_patch_h(rect[3]);
            ui.invoke_action("snip".into());
        }
    });
    picker.show()
}

pub fn capture([x, y, w, h]: [i32; 4], path: &std::path::Path) -> Result<(), String> {
    if !(4..=10000).contains(&w) || !(4..=10000).contains(&h) || w * h > 32_000_000 {
        return Err("选区尺寸超限".into());
    }
    std::thread::sleep(std::time::Duration::from_millis(130));
    let mut buf = vec![0u8; (w * h * 4) as usize];
    // SAFETY: the top-down 32-bit DIB has exactly w*h*4 bytes. Restore the selected
    // object before GetDIBits and release every GDI handle before returning.
    let ok = unsafe {
        let dc = GetDC(null_mut());
        if dc.is_null() {
            return Err("无法获取屏幕".into());
        }
        let mem = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        let previous = SelectObject(mem, bitmap);
        let copied = BitBlt(mem, 0, 0, w, h, dc, x, y, SRCCOPY | CAPTUREBLT);
        SelectObject(mem, previous);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let ok = copied != 0
            && GetDIBits(
                dc,
                bitmap,
                0,
                h as u32,
                buf.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            ) == h;
        DeleteObject(bitmap);
        DeleteDC(mem);
        ReleaseDC(null_mut(), dc);
        ok
    };
    if !ok {
        return Err("截图失败".into());
    }
    for px in buf.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
        px[3] = 255;
    }
    image::save_buffer(path, &buf, w as u32, h as u32, image::ColorType::Rgba8)
        .map_err(|e| e.to_string())
}
