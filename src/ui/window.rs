//! A real window with Windows 11 glass behind it, that draws itself with `Ui`.

use super::{Event, Key, Pointer, State, Ui, paint::*, reader::{self, Reader}};
use crate::app::{self, Wish};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectComposition::*,
            Dwm::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Accessibility::UiaRootObjectId,
            Controls::{MARGINS, WM_MOUSELEAVE},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

/// What's in a window.
pub trait View {
    fn draw(&mut self, ui: &mut Ui);
    /// How tall the part at the top is that you can move the window with
    fn title_height(&self) -> f32 {
        52.0
    }
    fn uses_glass(&self) -> bool {
        true
    }
    /// The window came to the front.
    fn came_to_front(&mut self) {}
    /// The window was hidden, so it can forget what it can get again.
    fn went_away(&mut self) {}
    /// A message for this window only.
    fn message(&mut self, _message: u32, _w: usize, _l: isize) {}
    /// Someone wants to close the window. If this returns something, that happens instead.
    fn closing(&mut self) -> Option<Wish> {
        None
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// A normal window, in the middle of the screen
    Middle,
    /// On top of everything, over a part of the desktop: left, top, width and height in real pixels
    Cover { area: (i32, i32, i32, i32), scale: f32 },
    /// A small message near the clock that never takes the keyboard
    Corner,
}

#[derive(Clone, Copy)]
pub struct Kind {
    pub title: PCWSTR,
    pub width: f32,
    pub height: f32,
    /// The smallest size, or nothing for a window that always stays the same size
    pub least: Option<(f32, f32)>,
    /// The window it's in front of. That one waits until this is closed.
    pub owner: Option<HWND>,
    pub place: Place,
}

impl Kind {
    pub const fn normal(title: PCWSTR, width: f32, height: f32) -> Self {
        Self { title, width, height, least: None, owner: None, place: Place::Middle }
    }
}

/// The part that puts pictures on the screen.
struct Screen {
    paint: Painter,
    swap: IDXGISwapChain1,
    _parts: (IDCompositionDevice, IDCompositionTarget, IDCompositionVisual),
}

pub struct Window {
    kind: Kind,
    handle: Cell<HWND>,
    view: RefCell<Box<dyn View>>,
    state: RefCell<State>,
    screen: RefCell<Option<Screen>>,
    size: Cell<(u32, u32)>,
    scale: Cell<f32>,
    is_drawing: Cell<bool>,
    /// The first half of a letter that takes two messages, such as an emoji
    half_letter: Cell<u16>,
    /// Only there once a screen reader asked for it
    reader: RefCell<Option<Reader>>,
}

const CLASS: PCWSTR = w!("Glowcrop window");

/// The kinds of glass Windows can put behind a window
const STRONG_BLUR: i32 = 3;
const NO_GLASS: i32 = 1;
/// The timer for a view that rests until something changes
const WAKE: usize = 1;

impl Window {
    pub fn open(kind: Kind, view: Box<dyn View>) -> Result<Rc<Self>> {
        unsafe {
            let module = GetModuleHandleW(None)?.into();
            let icon = LoadImageW(Some(module), PCWSTR(1 as _), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE).map(|i| HICON(i.0)).unwrap_or_default();
            // Only the first one counts. After that it's there already.
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(on_message),
                hInstance: module,
                hIcon: icon,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            });
            // There's no WS_SYSMENU, because then Windows draws its own three buttons on the glass.
            let (extra, style) = match (kind.place, kind.least, kind.owner) {
                (Place::Cover { .. }, ..) => (WS_EX_TOPMOST | WS_EX_TOOLWINDOW, WINDOW_STYLE(0)),
                (Place::Corner, ..) => (WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_CAPTION),
                (Place::Middle, Some(_), _) => (WINDOW_EX_STYLE(0), WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX),
                (Place::Middle, None, None) => (WINDOW_EX_STYLE(0), WS_CAPTION | WS_MINIMIZEBOX),
                (Place::Middle, None, Some(_)) => (WINDOW_EX_STYLE(0), WS_CAPTION),
            };
            let window = Rc::new(Self {
                kind,
                handle: Cell::default(),
                view: RefCell::new(view),
                state: RefCell::default(),
                screen: RefCell::new(None),
                size: Cell::new((1, 1)),
                scale: Cell::new(1.0),
                is_drawing: Cell::new(false),
                half_letter: Cell::new(0),
                reader: RefCell::default(),
            });
            // Windows holds on to one, until the window is gone.
            let kept = Rc::into_raw(window.clone());
            CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | extra, CLASS, kind.title, WS_POPUP | style, 0, 0, 200, 200, kind.owner, None, Some(module), Some(kept as _))?;
            window.move_to_its_place();
            if kind.place == Place::Corner {
                // It's about the last screenshot, so it shouldn't be in the next one.
                let _ = SetWindowDisplayAffinity(window.handle(), WDA_EXCLUDEFROMCAPTURE);
            }
            window.refresh_glass();
            if let Some(owner) = kind.owner {
                let _ = EnableWindow(owner, false);
            }
            Ok(window)
        }
    }

    pub fn handle(&self) -> HWND {
        self.handle.get()
    }

    /// In the middle of the screen or of the window it belongs to, near the clock, or exactly where it was asked to be.
    fn move_to_its_place(&self) {
        unsafe {
            if let Place::Cover { area: (x, y, w, h), scale } = self.kind.place {
                self.scale.set(scale);
                let _ = SetWindowPos(self.handle(), Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_FRAMECHANGED);
                return;
            }
            let mut mouse = POINT::default();
            let _ = GetCursorPos(&mut mouse);
            let monitor = match self.kind.place {
                Place::Corner => MonitorFromPoint(mouse, MONITOR_DEFAULTTOPRIMARY),
                _ => MonitorFromWindow(self.kind.owner.unwrap_or(self.handle()), MONITOR_DEFAULTTOPRIMARY),
            };
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let room = info.rcWork;
            // On another screen the scale can be different, and that's only known once the window is there.
            let _ = SetWindowPos(self.handle(), None, room.left, room.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let scale = GetDpiForWindow(self.handle()) as f32 / 96.0;
            self.scale.set(scale);
            let mut around = room;
            if let Some(owner) = self.kind.owner {
                let _ = GetWindowRect(owner, &mut around);
            }
            let w = ((self.kind.width * scale) as i32).min(room.right - room.left);
            let h = ((self.kind.height * scale) as i32).min(room.bottom - room.top);
            let x = (around.left + around.right - w) / 2;
            let y = ((around.top + around.bottom - h) / 2).max(room.top);
            let gap = (14.0 * scale) as i32;
            let (x, y) = if self.kind.place == Place::Corner { (room.right - w - gap, room.bottom - h - gap) } else { (x, y) };
            let _ = SetWindowPos(self.handle(), None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }

    /// Asks Windows for the glass behind the window, or for none.
    pub fn refresh_glass(&self) {
        let set = |what: DWMWINDOWATTRIBUTE, value: i32| unsafe {
            let _ = DwmSetWindowAttribute(self.handle(), what, &value as *const i32 as _, 4);
        };
        if matches!(self.kind.place, Place::Cover { .. }) {
            set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0);
            set(DWMWA_TRANSITIONS_FORCEDISABLED, 1);
            return;
        }
        let glass = self.view.try_borrow().is_ok_and(|v| v.uses_glass());
        unsafe { _ = DwmExtendFrameIntoClientArea(self.handle(), &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 }) };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
        set(DWMWA_SYSTEMBACKDROP_TYPE, if glass { STRONG_BLUR } else { NO_GLASS });
    }

    pub fn show(&self) {
        if let Ok(mut view) = self.view.try_borrow_mut() {
            view.came_to_front(); // or the first frame would still show the old things
        }
        unsafe {
            #[cfg(feature = "film")]
            if let Some(how) = std::env::var_os("GLOWCROP_QUIET") {
                // For tests: a window that stays out of the way. With "edge" one pixel is on the screen, or it never gets to move.
                let x = if how == "edge" { 1 - self.size.get().0 as i32 } else { -5000 };
                let _ = SetWindowPos(self.handle(), None, x, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                self.draw(None);
                let _ = ShowWindow(self.handle(), SW_SHOWNA);
                return;
            }
            let how = if IsIconic(self.handle()).as_bool() { SW_RESTORE } else { SW_SHOW };
            let mut moves = BOOL(1);
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut moves as *mut BOOL as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            self.state.borrow_mut().is_calm = !moves.as_bool();
            self.draw(None); // so it's never empty
            if self.kind.place == Place::Corner {
                let _ = ShowWindow(self.handle(), SW_SHOWNOACTIVATE);
                return;
            }
            let _ = ShowWindow(self.handle(), how);
            // The settings window, if that one is open
            let front = GetLastActivePopup(self.handle());
            if !SetForegroundWindow(front).as_bool() || GetForegroundWindow() != front {
                // Windows only lets the program that got the last key or click come to the front. After this
                // empty move of the mouse, that's us.
                SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
                let _ = SetForegroundWindow(front);
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.handle()).as_bool() && !IsIconic(self.handle()).as_bool() }
    }

    /// Hides it at once, without fading, so it isn't in the picture.
    pub fn vanish(&self) {
        let fades = |stops: i32| unsafe { DwmSetWindowAttribute(self.handle(), DWMWA_TRANSITIONS_FORCEDISABLED, &stops as *const i32 as _, 4) };
        let _ = fades(1);
        self.hide();
        let _ = fades(0);
    }

    pub fn hide(&self) {
        unsafe { _ = ShowWindow(self.handle(), SW_HIDE) };
        // Nobody can see it, so give the memory back.
        self.screen.borrow_mut().take();
        if let Ok(mut view) = self.view.try_borrow_mut() {
            view.went_away();
        }
        app::rest_soon();
    }

    /// Passes on keys for a new shortcut.
    pub fn press(&self, key: u16, with: u8) {
        self.draw(Some(Event::Raw(key, with)));
    }

    pub fn redraw(&self) {
        unsafe { _ = InvalidateRect(Some(self.handle()), None, false) };
    }

    pub fn close(&self) {
        let Ok(instead) = self.view.try_borrow_mut().map(|mut v| v.closing()) else { return };
        if let Some(wish) = instead {
            return self.grant(wish);
        }
        unsafe {
            if let Some(owner) = self.kind.owner {
                // Before closing, or Windows brings some other program to the front.
                let _ = EnableWindow(owner, true);
            }
            let _ = DestroyWindow(self.handle());
        }
    }

    pub fn tell(&self, message: u32, w: usize, l: isize) {
        if let Ok(mut view) = self.view.try_borrow_mut() {
            view.message(message, w, l);
        }
        self.redraw();
    }

    // ---- Drawing ----

    fn make_screen(&self) -> Result<Screen> {
        let gpu = Gpu::shared()?;
        let (width, height) = self.size.get();
        unsafe {
            let factory: IDXGIFactory2 = gpu.dxgi.GetAdapter()?.GetParent()?;
            let swap = factory.CreateSwapChainForComposition(
                &gpu.d3d,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: width,
                    Height: height,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&gpu.dxgi)?;
            let target = composition.CreateTargetForHwnd(self.handle(), true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;
            Ok(Screen { paint: Painter::new(gpu, self.scale.get())?, swap, _parts: (composition, target, visual) })
        }
    }

    /// Draws the window, and lets it react to something the mouse or keyboard did.
    fn draw(&self, event: Option<Event>) {
        // Some of what a window does makes Windows send it a message, and then we'd be here twice.
        if self.is_drawing.replace(true) {
            self.redraw();
            return;
        }
        let mut left = event;
        for _ in 0..2 {
            // If the graphics card was reset, start over with a new link to it.
            if self.draw_once(&mut left).is_ok() {
                break;
            }
            self.screen.borrow_mut().take();
            Gpu::forget();
        }
        self.is_drawing.set(false);

        if let Some(reader) = &*self.reader.borrow() {
            let state = self.state.borrow();
            reader.update(&state.nodes, state.focus(), &state.status, self.scale.get());
        }
        let (wishes, pointer, is_moving, wake) = {
            let mut state = self.state.borrow_mut();
            (std::mem::take(&mut state.wishes), state.pointer, state.is_moving, state.wake)
        };
        if event.is_some() {
            self.show_pointer(pointer);
        }
        if is_moving {
            self.redraw();
        } else if let Some(seconds) = wake {
            unsafe { SetTimer(Some(self.handle()), WAKE, (seconds * 1000.0).ceil() as u32, None) };
        }
        for wish in wishes {
            self.grant(wish);
        }
    }

    fn draw_once(&self, event: &mut Option<Event>) -> Result<()> {
        let mut screen = self.screen.borrow_mut();
        if screen.is_none() {
            *screen = Some(self.make_screen()?);
        }
        let screen = screen.as_mut().ok_or_else(Error::empty)?;
        let (width, height) = self.size.get();
        screen.paint.scale = self.scale.get();
        unsafe {
            let now = screen.swap.GetDesc1()?;
            if (now.Width, now.Height) != (width, height) {
                screen.paint.dc.SetTarget(None);
                screen.swap.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
            let surface: IDXGISurface = screen.swap.GetBuffer(0)?;
            let kind = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target = screen.paint.dc.CreateBitmapFromDxgiSurface(&surface, Some(&kind))?;
            let mut state = self.state.borrow_mut();
            state.is_maximized = IsZoomed(self.handle()).as_bool();
            state.is_in_front = GetForegroundWindow() == self.handle();
            state.has_shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            state.has_control = GetKeyState(VK_CONTROL.0 as i32) < 0;
            draw_on(&screen.paint, &target, &mut **self.view.borrow_mut(), &mut state, event, (width, height))?;
            screen.paint.dc.SetTarget(None);
            screen.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    fn show_pointer(&self, pointer: Pointer) {
        let shape = match pointer {
            Pointer::Arrow => IDC_ARROW,
            Pointer::Hand => IDC_HAND,
            Pointer::Cross => IDC_CROSS,
            Pointer::Letters => IDC_IBEAM,
            Pointer::Move => IDC_SIZEALL,
            Pointer::Across => IDC_SIZEWE,
            Pointer::UpDown => IDC_SIZENS,
            Pointer::Falling => IDC_SIZENWSE,
            Pointer::Rising => IDC_SIZENESW,
        };
        unsafe {
            if let Ok(shape) = LoadCursorW(None, shape) {
                SetCursor(Some(shape));
            }
        }
    }

    fn grant(&self, wish: Wish) {
        unsafe {
            match wish {
                Wish::Minimize => _ = ShowWindow(self.handle(), SW_MINIMIZE),
                Wish::Maximize => _ = ShowWindow(self.handle(), if IsZoomed(self.handle()).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }),
                Wish::Close => self.close(),
                other => app::grant(other),
            }
        }
    }

    // ---- Messages from Windows ----

    fn place_of(&self, l: LPARAM) -> (f32, f32) {
        let scale = self.scale.get();
        ((l.0 as i16) as f32 / scale, ((l.0 >> 16) as i16) as f32 / scale)
    }

    /// Which part of the window is at a place on the screen: an edge, the title bar, or something inside.
    fn part_at(&self, l: LPARAM) -> u32 {
        let mut area = RECT::default();
        unsafe { _ = GetWindowRect(self.handle(), &mut area) };
        let (x, y) = ((l.0 as i16) as i32 - area.left, ((l.0 >> 16) as i16) as i32 - area.top);
        let scale = self.scale.get();
        if self.kind.least.is_some() && !unsafe { IsZoomed(self.handle()) }.as_bool() {
            let edge = (6.0 * scale) as i32;
            let column = if x < edge { 0 } else if x >= area.right - area.left - edge { 2 } else { 1 };
            let row = if y < edge { 0 } else if y >= area.bottom - area.top - edge { 2 } else { 1 };
            let part = [[HTTOPLEFT, HTTOP, HTTOPRIGHT], [HTLEFT, HTCLIENT, HTRIGHT], [HTBOTTOMLEFT, HTBOTTOM, HTBOTTOMRIGHT]][row][column];
            if part != HTCLIENT {
                return part;
            }
        }
        let at = (x as f32 / scale, y as f32 / scale);
        let title = self.view.try_borrow().map_or(0.0, |v| v.title_height());
        let is_busy = self.state.try_borrow().is_ok_and(|s| s.busy_places.iter().any(|p| p.has(at)));
        if at.1 < title && !is_busy { HTCAPTION } else { HTCLIENT }
    }

    fn react(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<isize> {
        unsafe {
            match message {
                WM_PAINT => {
                    let _ = ValidateRect(Some(self.handle()), None);
                    if IsWindowVisible(self.handle()).as_bool() && !IsIconic(self.handle()).as_bool() {
                        self.draw(None);
                    }
                }
                WM_ERASEBKGND => return Some(1),
                WM_TIMER if w.0 == WAKE => {
                    let _ = KillTimer(Some(self.handle()), WAKE);
                    self.redraw();
                }
                WM_SIZE if w.0 as u32 != SIZE_MINIMIZED => {
                    self.size.set((((l.0 as u32) & 0xFFFF).max(1), ((l.0 as u32) >> 16).max(1)));
                    if IsWindowVisible(self.handle()).as_bool() {
                        self.draw(None);
                    }
                }
                // The whole window is ours to draw, also where the title bar would be.
                WM_NCCALCSIZE if w.0 != 0 => {
                    if IsZoomed(self.handle()).as_bool() {
                        // Windows makes a maximized window a little too big, and expects the edges to be off the screen.
                        let area = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                        let x = GetSystemMetrics(SM_CXSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                        let y = GetSystemMetrics(SM_CYSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                        *area = RECT { left: area.left + x, top: area.top + y, right: area.right - x, bottom: area.bottom - y };
                    }
                }
                // Without the -1, Windows can draw its own title bar over ours.
                // And a message near the clock always gets the glass of a window that's in front.
                WM_NCACTIVATE => return Some(DefWindowProcW(self.handle(), message, if self.kind.place == Place::Corner { WPARAM(1) } else { w }, LPARAM(-1)).0),
                WM_NCHITTEST if self.kind.place != Place::Middle => return Some(HTCLIENT as isize),
                WM_NCHITTEST => return Some(self.part_at(l) as isize),
                WM_MOUSEACTIVATE if self.kind.place == Place::Corner => return Some(MA_NOACTIVATE as isize),
                // It covers more than one screen, and those can have different scales.
                WM_DPICHANGED if matches!(self.kind.place, Place::Cover { .. }) => {}
                WM_GETMINMAXINFO => {
                    let (w, h) = self.kind.least?;
                    let scale = self.scale.get();
                    (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (w * scale) as i32, y: (h * scale) as i32 };
                }
                WM_DPICHANGED => {
                    self.scale.set((w.0 & 0xFFFF) as f32 / 96.0);
                    let area = &*(l.0 as *const RECT);
                    let _ = SetWindowPos(self.handle(), None, area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    self.redraw();
                }
                WM_ACTIVATE => {
                    if w.0 & 0xFFFF != 0
                        && let Ok(mut view) = self.view.try_borrow_mut()
                    {
                        view.came_to_front();
                    }
                    self.redraw();
                    return None;
                }
                WM_MOUSEMOVE => {
                    let mut leave = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.handle(), dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut leave);
                    let (x, y) = self.place_of(l);
                    self.draw(Some(Event::Move(x, y)));
                }
                WM_MOUSELEAVE => self.draw(Some(Event::Leave)),
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    SetCapture(self.handle());
                    let (x, y) = self.place_of(l);
                    self.draw(Some(Event::Press(x, y)));
                }
                WM_LBUTTONUP => {
                    let (x, y) = self.place_of(l);
                    self.draw(Some(Event::Release(x, y)));
                    let _ = ReleaseCapture();
                }
                WM_RBUTTONUP => {
                    let (x, y) = self.place_of(l);
                    self.draw(Some(Event::Back(x, y)));
                }
                // Something else took the mouse while the button was down.
                WM_CAPTURECHANGED => {
                    if self.state.try_borrow().is_ok_and(|s| s.has_mouse_down()) {
                        self.draw(Some(Event::Release(-1e6, -1e6)));
                    }
                }
                WM_MOUSEWHEEL => self.draw(Some(Event::Wheel(((w.0 >> 16) as i16) as f32 / 120.0))),
                WM_SETCURSOR if (l.0 as u32) & 0xFFFF == HTCLIENT => {
                    let pointer = self.state.try_borrow().map_or(Pointer::Arrow, |s| s.pointer);
                    self.show_pointer(pointer);
                    return Some(1);
                }
                // Windows only tells about Print Screen when it's let go.
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP if self.state.try_borrow().is_ok_and(|s| s.records_keys) => {
                    if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) || w.0 as u16 == VK_SNAPSHOT.0 {
                        self.draw(Some(Event::Raw(w.0 as u16, crate::shortcut::held())));
                    }
                }
                WM_KEYDOWN => {
                    let is_down = |key: VIRTUAL_KEY| GetKeyState(key.0 as i32) < 0;
                    let key = match VIRTUAL_KEY(w.0 as u16) {
                        VK_TAB => Key::Tab,
                        VK_RETURN => Key::Enter,
                        VK_SPACE => Key::Space,
                        VK_ESCAPE => Key::Escape,
                        VK_LEFT => Key::Left,
                        VK_RIGHT => Key::Right,
                        VK_UP => Key::Up,
                        VK_DOWN => Key::Down,
                        VK_HOME => Key::Home,
                        VK_END => Key::End,
                        VK_PRIOR => Key::PageUp,
                        VK_NEXT => Key::PageDown,
                        VK_BACK => Key::Backspace,
                        VK_DELETE => Key::Delete,
                        VIRTUAL_KEY(letter @ 0x41..=0x5A) if is_down(VK_CONTROL) && !is_down(VK_MENU) => Key::Command(letter as u8 as char),
                        _ => return None,
                    };
                    self.draw(Some(Event::Key(key, is_down(VK_SHIFT))));
                }
                WM_CHAR if w.0 >= 32 => {
                    let half = self.half_letter.replace(if (0xD800..0xDC00).contains(&w.0) { w.0 as u16 } else { 0 });
                    if let Some(Ok(letter)) = char::decode_utf16([half, w.0 as u16].into_iter().filter(|&c| c != 0)).next() {
                        self.draw(Some(Event::Letter(letter)));
                    }
                }
                WM_GETOBJECT if l.0 as i32 == UiaRootObjectId => {
                    if self.reader.borrow().is_none() {
                        *self.reader.borrow_mut() = Some(Reader::new(self.handle()));
                        self.draw(None);
                    }
                    return self.reader.borrow().as_ref().map(|reader| reader.answer(w, l).0);
                }
                reader::CLICK | reader::SLIDE | reader::FOCUS => {
                    if let Ok(mut state) = self.state.try_borrow_mut() {
                        match message {
                            reader::CLICK => state.asked = w.0 as u64,
                            reader::SLIDE => state.asked_value = Some((w.0 as u64, f64::from_bits(l.0 as u64))),
                            _ => state.set_focus(w.0 as u64),
                        }
                    }
                    self.draw(None);
                }
                WM_CLOSE => self.close(),
                WM_DESTROY => {
                    self.screen.borrow_mut().take();
                    self.reader.borrow_mut().take();
                    app::rest_soon();
                    app::grant(Wish::Closed(self.handle().0 as isize));
                }
                WM_QUERYENDSESSION => return Some(1),
                WM_APP.. => self.tell(message, w.0, l.0),
                _ => return None,
            }
        }
        Some(0)
    }
}

/// Runs a view, and once more if something changed, so everything on the picture is up to date.
pub fn draw_on(paint: &Painter, target: &ID2D1Bitmap1, view: &mut dyn View, state: &mut State, event: &mut Option<Event>, size: (u32, u32)) -> Result<()> {
    let (width, height) = (size.0 as f32 / paint.scale, size.1 as f32 / paint.scale);
    unsafe {
        paint.dc.SetTarget(target);
        paint.dc.SetDpi(96.0 * paint.scale, 96.0 * paint.scale);
        paint.dc.BeginDraw();
        paint.next_frame();
        let step = state.step;
        for _ in 0..3 {
            paint.dc.Clear(None);
            let mut ui = Ui::new(paint, state, event.take(), width, height);
            view.draw(&mut ui);
            ui.finish();
            if !state.needs_another {
                break;
            }
            state.step = step.map(|_| 0.0); // time only passes once
        }
        state.step = step;
        paint.dc.EndDraw(None, None)
    }
}

extern "system" fn on_message(handle: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let window = (*(l.0 as *const CREATESTRUCTW)).lpCreateParams as *const Window;
            (*window).handle.set(handle);
            SetWindowLongPtrW(handle, GWLP_USERDATA, window as isize);
        }
        let pointer = GetWindowLongPtrW(handle, GWLP_USERDATA) as *const Window;
        if pointer.is_null() {
            return DefWindowProcW(handle, message, w, l);
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(handle, GWLP_USERDATA, 0);
            drop(Rc::from_raw(pointer));
            return DefWindowProcW(handle, message, w, l);
        }
        // Keep it alive while it works, because it can close itself.
        Rc::increment_strong_count(pointer);
        let window = Rc::from_raw(pointer);
        match window.react(message, w, l) {
            Some(answer) => LRESULT(answer),
            None => DefWindowProcW(handle, message, w, l),
        }
    }
}
