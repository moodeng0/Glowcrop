//! Tells screen readers, such as Narrator, what's in a window, and lets them use it.
//! Windows itself only sees one big picture, because Glowcrop draws its own buttons.

#![allow(non_upper_case_globals)] // Windows' own names

use super::{Id, Node, Role};
use std::{cell::RefCell, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::SAFEARRAY, Ole::*, Variant::*},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::*,
};

/// Sent to the window when a screen reader clicks a control. The first number is its id.
pub const CLICK: u32 = WM_APP + 20;
/// Moves a slider. The second number is the value, bit by bit.
pub const SLIDE: u32 = WM_APP + 21;
/// Gives a control the keyboard.
pub const FOCUS: u32 = WM_APP + 22;

/// What a window shares with screen readers.
#[derive(Default)]
pub struct Shown {
    nodes: Vec<Node>,
    focus: Id,
    words: String,
    scale: f32,
}

/// One control, or the whole window if there's no id. It's only ever used on the window's own thread.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IToggleProvider,
    ISelectionItemProvider,
    IRangeValueProvider,
    IValueProvider,
    Agile = false
)]
struct Part {
    shared: OneThread,
    id: Option<Id>,
}

/// Every call from a screen reader is brought to the window's thread by Windows, because of the option
/// "UseComThreading" below. So this never really goes to another thread, but Rust can't know that.
#[derive(Clone)]
struct OneThread {
    window: HWND,
    shown: Rc<RefCell<Shown>>,
}
unsafe impl Send for OneThread {}
unsafe impl Sync for OneThread {}

pub struct Reader(OneThread);

impl Reader {
    pub fn new(window: HWND) -> Self {
        Self(OneThread { window, shown: Default::default() })
    }

    fn part(&self, id: Option<Id>) -> IRawElementProviderSimple {
        Part { shared: self.0.clone(), id }.into()
    }

    /// The answer when Windows asks what's in the window.
    pub fn answer(&self, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { UiaReturnRawElementProvider(self.0.window, w, l, &self.part(None)) }
    }

    /// Call this after drawing. Tells the reader what's different.
    pub fn update(&self, nodes: &[Node], focus: Id, words: &str, scale: f32) {
        // The keyboard is on a whole row of choices, but people want to hear which one is chosen.
        let focus = nodes.iter().find(|n| n.id == focus || n.group == focus && focus != 0 && n.is_on).map_or(0, |n| n.id);
        let new = Shown { nodes: nodes.to_vec(), focus, words: words.to_string(), scale };
        let old = self.0.shown.replace(new);
        if !unsafe { UiaClientsAreListening() }.as_bool() {
            return;
        }
        unsafe {
            if focus != 0 && focus != old.focus {
                let _ = UiaRaiseAutomationEvent(&self.part(Some(focus)), UIA_AutomationFocusChangedEventId);
            }
            for node in nodes {
                let Some(before) = old.nodes.iter().find(|n| n.id == node.id) else { continue };
                if before.is_on != node.is_on && node.role == Role::Check {
                    let state = |on: bool| VARIANT::from(on as i32);
                    let _ = UiaRaiseAutomationPropertyChangedEvent(&self.part(Some(node.id)), UIA_ToggleToggleStatePropertyId, &state(before.is_on), &state(node.is_on));
                }
                if before.value != node.value && node.role == Role::Slider && node.id == focus {
                    let value = |n: &Node| VARIANT::from(number(n));
                    let _ = UiaRaiseAutomationPropertyChangedEvent(&self.part(Some(node.id)), UIA_RangeValueValuePropertyId, &value(before), &value(node));
                }
            }
            if !words.is_empty() && !old.words.is_empty() && words != old.words {
                let _ = UiaRaiseNotificationEvent(&self.part(None), NotificationKind_Other, NotificationProcessing_MostRecent, &words.into(), &"status".into());
            }
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { _ = UiaDisconnectProvider(&self.part(None)) };
    }
}

fn number(node: &Node) -> f64 {
    node.value.trim_end_matches('%').parse().unwrap_or(0.0)
}

/// Nothing to give back, which isn't a mistake.
fn nothing<T>() -> Result<T> {
    Err(Error::empty())
}

impl Part_Impl {
    fn node(&self) -> Result<Node> {
        let id = self.id.ok_or_else(Error::empty)?;
        let gone = || Error::from(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32));
        self.shared.shown.borrow().nodes.iter().find(|n| n.id == id).cloned().ok_or_else(gone)
    }

    fn other(&self, id: Option<Id>) -> Part {
        Part { shared: self.shared.clone(), id }
    }

    fn ask(&self, what: u32, value: isize) -> Result<()> {
        let id = self.node()?.id;
        unsafe { PostMessageW(Some(self.shared.window), what, WPARAM(id as usize), LPARAM(value)) }
    }

    /// Where the window is on the screen.
    fn corner(&self) -> RECT {
        let mut area = RECT::default();
        unsafe { _ = GetWindowRect(self.shared.window, &mut area) };
        area
    }
}

impl IRawElementProviderSimple_Impl for Part_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let Ok(node) = self.node() else { return nothing() };
        match (pattern, node.role) {
            (UIA_InvokePatternId, Role::Button) => Ok(self.to_interface::<IInvokeProvider>().into()),
            (UIA_TogglePatternId, Role::Check) => Ok(self.to_interface::<IToggleProvider>().into()),
            (UIA_SelectionItemPatternId, Role::Choice) => Ok(self.to_interface::<ISelectionItemProvider>().into()),
            (UIA_RangeValuePatternId, Role::Slider) if node.range.is_some() => Ok(self.to_interface::<IRangeValueProvider>().into()),
            (UIA_ValuePatternId, Role::Box | Role::Slider) => Ok(self.to_interface::<IValueProvider>().into()),
            _ => nothing(),
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let Ok(node) = self.node() else { return Ok(VARIANT::default()) }; // Windows knows about the window itself
        Ok(match property {
            UIA_NamePropertyId => node.name.as_str().into(),
            UIA_ControlTypePropertyId => {
                let kind = match node.role {
                    Role::Button => UIA_ButtonControlTypeId,
                    Role::Choice => UIA_RadioButtonControlTypeId,
                    Role::Check => UIA_CheckBoxControlTypeId,
                    Role::Slider => UIA_SliderControlTypeId,
                    Role::Box => UIA_EditControlTypeId,
                };
                kind.0.into()
            }
            UIA_IsEnabledPropertyId => node.is_enabled.into(),
            UIA_IsKeyboardFocusablePropertyId => node.is_enabled.into(),
            UIA_HasKeyboardFocusPropertyId => (self.shared.shown.borrow().focus == node.id).into(),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            UIA_IsOffscreenPropertyId => (node.area.w <= 0.0 || node.area.h <= 0.0).into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.id.is_some() { nothing() } else { unsafe { UiaHostProviderFromHwnd(self.shared.window) } }
    }
}

impl IRawElementProviderFragment_Impl for Part_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let shown = self.shared.shown.borrow();
        let ids: Vec<Id> = shown.nodes.iter().map(|n| n.id).collect();
        let at = self.id.and_then(|id| ids.iter().position(|&i| i == id));
        let found = match (direction, at) {
            (NavigateDirection_Parent, Some(_)) => return Ok(self.other(None).into()),
            (NavigateDirection_FirstChild, None) if self.id.is_none() => ids.first(),
            (NavigateDirection_LastChild, None) if self.id.is_none() => ids.last(),
            (NavigateDirection_NextSibling, Some(at)) => ids.get(at + 1),
            (NavigateDirection_PreviousSibling, Some(at)) => at.checked_sub(1).and_then(|at| ids.get(at)),
            _ => None,
        };
        found.map(|&id| self.other(Some(id)).into()).ok_or_else(Error::empty)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let Some(id) = self.id else { return Ok(std::ptr::null_mut()) };
        unsafe {
            let list = SafeArrayCreateVector(VT_I4, 0, 3);
            for (i, part) in [UiaAppendRuntimeId as i32, (id >> 32) as i32, id as i32].iter().enumerate() {
                SafeArrayPutElement(list, &(i as i32), part as *const i32 as _)?;
            }
            Ok(list)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let Ok(node) = self.node() else { return Ok(UiaRect::default()) };
        let (corner, scale) = (self.corner(), self.shared.shown.borrow().scale as f64);
        let (x, y) = (corner.left as f64 + node.area.x as f64 * scale, corner.top as f64 + node.area.y as f64 * scale);
        Ok(UiaRect { left: x, top: y, width: node.area.w as f64 * scale, height: node.area.h as f64 * scale })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        if self.id.is_none() {
            return Ok(());
        }
        self.ask(FOCUS, 0)
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.other(None).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Part_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let corner = self.corner();
        let shown = self.shared.shown.borrow();
        let at = ((x as f32 - corner.left as f32) / shown.scale, (y as f32 - corner.top as f32) / shown.scale);
        let found = shown.nodes.iter().rev().find(|n| n.area.has(at));
        found.map(|n| self.other(Some(n.id)).into()).ok_or_else(Error::empty)
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        match self.shared.shown.borrow().focus {
            0 => nothing(),
            id => Ok(self.other(Some(id)).into()),
        }
    }
}

impl IInvokeProvider_Impl for Part_Impl {
    fn Invoke(&self) -> Result<()> {
        self.ask(CLICK, 0)
    }
}

impl IToggleProvider_Impl for Part_Impl {
    fn Toggle(&self) -> Result<()> {
        self.ask(CLICK, 0)
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if self.node()?.is_on { ToggleState_On } else { ToggleState_Off })
    }
}

impl ISelectionItemProvider_Impl for Part_Impl {
    fn Select(&self) -> Result<()> {
        self.ask(CLICK, 0)
    }
    fn AddToSelection(&self) -> Result<()> {
        self.ask(CLICK, 0)
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into())
    }
    fn IsSelected(&self) -> Result<BOOL> {
        Ok(self.node()?.is_on.into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        nothing()
    }
}

impl IRangeValueProvider_Impl for Part_Impl {
    fn SetValue(&self, value: f64) -> Result<()> {
        self.ask(SLIDE, value.to_bits() as isize)
    }
    fn Value(&self) -> Result<f64> {
        Ok(number(&self.node()?))
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.node()?.is_enabled).into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.node()?.range.unwrap_or_default().1)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.node()?.range.unwrap_or_default().0)
    }
    fn LargeChange(&self) -> Result<f64> {
        let (least, most) = self.node()?.range.unwrap_or_default();
        Ok((most - least) / 10.0)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(1.0)
    }
}

impl IValueProvider_Impl for Part_Impl {
    fn SetValue(&self, _: &PCWSTR) -> Result<()> {
        Err(HRESULT(UIA_E_INVALIDOPERATION as i32).into()) // type it instead
    }
    fn Value(&self) -> Result<BSTR> {
        Ok(self.node()?.value.as_str().into())
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}
