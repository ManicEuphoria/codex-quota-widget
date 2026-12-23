use super::Store;
use tauri::{
    LogicalPosition, LogicalSize, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow,
};

type Point = PhysicalPosition<i32>;
type Size = PhysicalSize<u32>;

struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    margin: i32,
}

impl Area {
    fn new(monitor: &Monitor) -> Self {
        let work = monitor.work_area();
        let left = work.position.x;
        let top = work.position.y;
        Self {
            left,
            top,
            right: left + work.size.width as i32,
            bottom: top + work.size.height as i32,
            margin: (24.0 * monitor.scale_factor()).round() as i32,
        }
    }

    fn anchor(&self, pos: Point, size: Size) -> &'static str {
        let right = 2 * pos.x + size.width as i32 >= self.left + self.right;
        let bottom = 2 * pos.y + size.height as i32 >= self.top + self.bottom;
        match (right, bottom) {
            (false, false) => "tl",
            (true, false) => "tr",
            (false, true) => "bl",
            (true, true) => "br",
        }
    }

    fn clamp(&self, pos: Point, size: Size) -> Point {
        Point::new(
            pos.x.clamp(self.left, (self.right - size.width as i32).max(self.left)),
            pos.y.clamp(self.top, (self.bottom - size.height as i32).max(self.top)),
        )
    }
}

// 同一固定角只加减物理尺寸差，不随卡片中心或内容高度重新选角。
fn place(mut pos: Point, old: Size, new: Size, anchor: &str) -> Point {
    if anchor.ends_with('r') {
        pos.x += old.width as i32 - new.width as i32;
    }
    if anchor.starts_with('b') {
        pos.y += old.height as i32 - new.height as i32;
    }
    pos
}

pub fn restore(window: &WebviewWindow, saved: Option<Point>) -> tauri::Result<Point> {
    if let Some(pos) = saved {
        for monitor in window.available_monitors()? {
            let origin = monitor.position();
            let size = monitor.size();
            if (origin.x..origin.x + size.width as i32).contains(&pos.x)
                && (origin.y..origin.y + size.height as i32).contains(&pos.y)
            {
                #[cfg(target_os = "macos")]
                window.set_position(pos.to_logical::<f64>(monitor.scale_factor()))?;
                #[cfg(not(target_os = "macos"))]
                window.set_position(pos)?;
                return window.outer_position();
            }
        }
    }
    if let Some(monitor) = window.primary_monitor()? {
        let area = Area::new(&monitor);
        let size = window.outer_size()?;
        window.set_position(Point::new(
            area.right - size.width as i32 - area.margin,
            area.bottom - size.height as i32 - area.margin,
        ))?;
    }
    window.outer_position()
}

// 选角和存盘都按可见区域计算。Windows 首次布局前尚未设置窗口区域。
fn visible_bounds(window: &WebviewWindow) -> tauri::Result<(Point, Size)> {
    let pos = window.outer_position()?;
    #[cfg(windows)]
    {
        use windows::Win32::Graphics::Gdi::{GetWindowRgnBox, RGN_ERROR};
        let mut rect = windows::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRgnBox(window.hwnd()?, &mut rect) } != RGN_ERROR {
            return Ok((
                Point::new(pos.x + rect.left, pos.y + rect.top),
                Size::new(
                    (rect.right - rect.left) as u32,
                    (rect.bottom - rect.top) as u32,
                ),
            ));
        }
    }
    Ok((pos, window.outer_size()?))
}

#[cfg(windows)]
fn clip_window(
    window: &WebviewWindow,
    pos: Point,
    size: Size,
    card: Size,
    anchor: &str,
) -> tauri::Result<()> {
    use windows::Win32::{
        Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn},
        UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER},
    };

    // 开合前后卡片原点相同，只切换可见和可点击区域，避免 WM_SIZE 触发 WebView2 重排。
    let origin = place(pos, size, card, anchor);
    let hwnd = window.hwnd()?;
    if window.outer_size()? != card || window.outer_position()? != origin {
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                origin.x,
                origin.y,
                card.width as i32,
                card.height as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }
        .map_err(std::io::Error::from)?;
    }

    let (x, y) = (pos.x - origin.x, pos.y - origin.y);
    unsafe {
        let region = CreateRectRgn(x, y, x + size.width as i32, y + size.height as i32);
        if region.is_invalid() {
            return Err(std::io::Error::other("CreateRectRgn 失败").into());
        }
        // 仅成功时系统接管区域句柄。
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
            return Err(std::io::Error::other("SetWindowRgn 失败").into());
        }
    }
    Ok(())
}

#[tauri::command]
pub fn resize(
    window: WebviewWindow,
    width: f64,
    height: f64,
    anchor: Option<String>,
    card: LogicalSize<f64>,
) -> tauri::Result<String> {
    let (pos, old) = visible_bounds(&window)?;
    let scale = window.scale_factor()?;
    let new = LogicalSize::new(width, height).to_physical(scale);
    let (next, anchor) = if let Some(anchor) = anchor {
        (place(pos, old, new, &anchor), anchor)
    } else if let Some(monitor) = window.current_monitor()? {
        // 首次布局时把旧配置中可能越界的窗口移回工作区。
        let area = Area::new(&monitor);
        let next = area.clamp(pos, new);
        (next, area.anchor(next, new).into())
    } else {
        (pos, "tl".into())
    };
    #[cfg(target_os = "macos")]
    {
        let right = anchor.ends_with('r');
        let top = anchor.starts_with('t');
        window.with_webview(move |webview| {
            use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindow};

            // with_webview 在主线程提供有效的 NSWindow 和 WKWebView（NSView 子类）。
            let native = unsafe { &*webview.ns_window().cast::<NSWindow>() };
            let view = unsafe { &*webview.inner().cast::<NSView>() };
            // 保持网页按卡片尺寸排版，只让窗口裁切它，避免缩放窗口时显示上一帧的布局。
            view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewNotSizable);
            let mut bounds = view.frame();
            bounds.size.width = card.width;
            bounds.size.height = card.height;
            bounds.origin.x = if right { width - card.width } else { 0.0 };
            bounds.origin.y = if top { height - card.height } else { 0.0 };
            view.setFrame(bounds);

            // AppKit 的原点在左下角，一次提交位置和尺寸。
            let mut frame = native.frame();
            frame.origin.x += (next.x - pos.x) as f64 / scale;
            frame.origin.y += (pos.y - next.y) as f64 / scale + frame.size.height - height;
            frame.size.width = width;
            frame.size.height = height;
            native.setFrame_display(frame, true);
        })?;
    }
    #[cfg(windows)]
    clip_window(&window, next, new, card.to_physical(scale), &anchor)?;
    #[cfg(not(any(target_os = "macos", windows)))]
    if old != new || pos != next {
        let _ = card;
        window.set_size(new)?;
        window.set_position(next)?;
    }
    Ok(anchor)
}

// 只接受本次拖动的绝对落点，不监听异步 Moved，避免把开合引起的移动当成拖动。
#[tauri::command]
pub fn drag(
    window: WebviewWindow,
    x: f64,
    y: f64,
    pill: Option<LogicalSize<f64>>,
) -> tauri::Result<Option<&'static str>> {
    window.set_position(LogicalPosition::new(x, y))?;
    // 松手时才传胶囊尺寸。启动总是先恢复胶囊，拖的是卡片也要保存同一角的胶囊坐标。
    let Some(pill) = pill else {
        return Ok(None);
    };
    let Some(monitor) = window.current_monitor()? else {
        return Ok(None);
    };
    let (pos, size) = visible_bounds(&window)?;
    let anchor = Area::new(&monitor).anchor(pos, size);
    let position = place(pos, size, pill.to_physical(monitor.scale_factor()), anchor);
    window.state::<Store>().update(|saved| saved.position = position)?;
    Ok(Some(anchor))
}

// macOS 未激活时 WKWebView 收不到进出事件。离开满 0.5 秒时先采样，
// 避免前端计时器在两次采样之间用旧坐标收回卡片。
#[cfg(target_os = "macos")]
pub fn watch_hover(window: WebviewWindow) {
    use std::time::{Duration, Instant};
    use tauri::Emitter;

    std::thread::spawn(move || {
        // tao 的光标坐标按主屏缩放，窗口坐标按所在屏缩放。
        let Ok(Some(primary)) = window.primary_monitor() else {
            return;
        };
        let mut last = (false, false);
        let mut leave_at: Option<Instant> = None;
        let interval = Duration::from_millis(100);
        let mut wait = interval;
        loop {
            std::thread::sleep(wait);
            wait = interval;
            let now = Instant::now();
            let (Ok(cursor), Ok(pos), Ok(size), Ok(scale)) = (
                window.cursor_position(),
                window.outer_position(),
                window.outer_size(),
                window.scale_factor(),
            ) else {
                continue;
            };
            let cursor = cursor.to_logical::<f64>(primary.scale_factor());
            let pos = pos.to_logical::<f64>(scale);
            let size = size.to_logical::<f64>(scale);
            let (x, y) = (cursor.x - pos.x, cursor.y - pos.y);
            let inside = x >= 0.0 && x < size.width && y >= 0.0 && y < size.height;
            // 胶囊不含 14px 阴影，卡片按整个窗口判断离开。
            let over = x >= 14.0 && x < size.width - 14.0 && y >= 14.0 && y < size.height - 14.0;
            if (inside, over) != last {
                last = (inside, over);
                leave_at = (!inside).then(|| Instant::now() + Duration::from_millis(500));
                let _ = window.emit(
                    "widget://hover",
                    serde_json::json!({ "inside": inside, "over": over }),
                );
            }
            if let Some(at) = leave_at {
                if now >= at {
                    leave_at = None;
                    let _ = window.emit("widget://leave", ());
                } else {
                    wait = interval.min(at.saturating_duration_since(Instant::now()));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area {
        left: -2000,
        top: 50,
        right: 0,
        bottom: 1450,
        margin: 48,
    };

    #[test]
    fn round_trip_keeps_each_corner_even_when_card_crosses_center() {
        let pill = Size::new(412, 148);
        let card = Size::new(664, 492);
        for (x, y, anchor, cx, cy) in [
            (-1210, 670, "tl", -1210, 670),
            (-1200, 670, "tr", -1452, 670),
            (-1210, 680, "bl", -1210, 336),
            (-1200, 680, "br", -1452, 336),
        ] {
            let pos = Point::new(x, y);
            assert_eq!(AREA.anchor(pos, pill), anchor);
            let expanded = place(pos, pill, card, anchor);
            assert_eq!(expanded, Point::new(cx, cy));
            assert_ne!(AREA.anchor(expanded, card), anchor);
            assert_eq!(place(expanded, card, pill, anchor), pos);
        }
    }

    #[test]
    fn restores_window_within_work_area() {
        assert_eq!(
            AREA.clamp(Point::new(-52, 1400), Size::new(412, 148)),
            Point::new(-412, 1302)
        );
    }
}
