//! Pure OS-provided `Windows.UI.Composition` Desktop Acrylic (Base & Thin)
//! attached behind GPUI's topmost DirectComposition swapchain visual.
//!
//! Uses only inbox Windows 10/11 WinRT Composition + Direct2D effect interop
//! (no Windows App SDK dependency).
use std::cell::RefCell;
use std::collections::HashMap;

use super::AcrylicTokens;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::System::{DispatcherQueue, DispatcherQueueController};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBrush, CompositionEffectSourceParameter, Compositor, SpriteVisual,
};
use windows::Win32::Foundation::{E_INVALIDARG, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BLEND_MODE_COLOR, D2D1_BLEND_MODE_LUMINOSITY, D2D1_BORDER_MODE_HARD,
    D2D1_COMPOSITE_MODE_SOURCE_OVER,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1Blend, CLSID_D2D1Composite, CLSID_D2D1Flood, CLSID_D2D1GaussianBlur,
    D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetPropW, GetWindowLongPtrW, RemovePropW,
    SetPropW, SetWindowLongPtrW, WM_NCDESTROY, WNDPROC,
};
use windows_core::{GUID, HSTRING, Interface, PCWSTR, Result as WinResult, implement, w};
use windows_numerics::Vector2;

/// WinUI `AcrylicBrush::sc_blurRadius` (30 DIPs).
const ACRYLIC_BLUR_SIGMA: f32 = 30.0;
const ORIG_WNDPROC_PROP: PCWSTR = w!("FluentGpuiCompOrigWndProc");

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct D2DEffect {
    name: RefCell<HSTRING>,
    clsid: GUID,
    properties: Vec<IPropertyValue>,
    sources: Vec<IGraphicsEffectSource>,
}

impl D2DEffect {
    fn create(
        name: &str,
        clsid: GUID,
        properties: Vec<IPropertyValue>,
        sources: Vec<IGraphicsEffectSource>,
    ) -> IGraphicsEffect {
        Self {
            name: RefCell::new(HSTRING::from(name)),
            clsid,
            properties,
            sources,
        }
        .into()
    }
}

impl IGraphicsEffectSource_Impl for D2DEffect_Impl {}

impl IGraphicsEffect_Impl for D2DEffect_Impl {
    fn Name(&self) -> WinResult<HSTRING> {
        Ok(self.name.borrow().clone())
    }

    fn SetName(&self, name: &HSTRING) -> WinResult<()> {
        *self.name.borrow_mut() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for D2DEffect_Impl {
    fn GetEffectId(&self) -> WinResult<GUID> {
        Ok(self.clsid)
    }

    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> WinResult<()> {
        Err(E_INVALIDARG.into())
    }

    fn GetPropertyCount(&self) -> WinResult<u32> {
        Ok(self.properties.len() as u32)
    }

    fn GetProperty(&self, index: u32) -> WinResult<IPropertyValue> {
        self.properties
            .get(index as usize)
            .cloned()
            .ok_or_else(|| E_INVALIDARG.into())
    }

    fn GetSource(&self, index: u32) -> WinResult<IGraphicsEffectSource> {
        self.sources
            .get(index as usize)
            .cloned()
            .ok_or_else(|| E_INVALIDARG.into())
    }

    fn GetSourceCount(&self) -> WinResult<u32> {
        Ok(self.sources.len() as u32)
    }
}

struct CompositionHost {
    target: DesktopWindowTarget,
    visual: SpriteVisual,
}

impl CompositionHost {
    fn close(self) {
        let _ = self.visual.SetBrush(None);
        let _ = self.target.SetRoot(None);
        let _ = self.target.Close();
        let _ = self.visual.Close();
    }
}

thread_local! {
    static COMPOSITOR: RefCell<Option<(Option<DispatcherQueueController>, Compositor)>> =
        const { RefCell::new(None) };
    static HOSTS: RefCell<HashMap<isize, CompositionHost>> = RefCell::new(HashMap::new());
}

fn ensure_compositor() -> WinResult<Compositor> {
    COMPOSITOR.with(|slot| {
        if let Some((_, compositor)) = slot.borrow().as_ref() {
            return Ok(compositor.clone());
        }
        let controller = if DispatcherQueue::GetForCurrentThread().is_ok() {
            None
        } else {
            let options = DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            };
            // SAFETY: Creates a DispatcherQueue bound to the current UI thread.
            Some(unsafe { CreateDispatcherQueueController(options)? })
        };
        let compositor = Compositor::new()?;
        *slot.borrow_mut() = Some((controller, compositor.clone()));
        Ok(compositor)
    })
}

fn pv_u32(v: u32) -> WinResult<IPropertyValue> {
    PropertyValue::CreateUInt32(v)?.cast()
}

fn pv_f32(v: f32) -> WinResult<IPropertyValue> {
    PropertyValue::CreateSingle(v)?.cast()
}

fn pv_rgba(color: gpui::Rgba, alpha: f32) -> WinResult<IPropertyValue> {
    let arr = [color.r, color.g, color.b, alpha.clamp(0.0, 1.0)];
    PropertyValue::CreateSingleArray(&arr)?.cast()
}

fn build_acrylic_brush(compositor: &Compositor, tokens: AcrylicTokens) -> WinResult<CompositionBrush> {
    let host_backdrop = compositor.CreateHostBackdropBrush()?;
    let backdrop_param: IGraphicsEffectSource =
        CompositionEffectSourceParameter::Create(&HSTRING::from("Backdrop"))?.cast()?;

    // Composite the host backdrop over an opaque fallback so Gaussian blur never
    // samples transparent edges (matches WinUI `AcrylicBrush::CreateAcrylicBrushCompositionEffectFactory`).
    let fallback_flood: IGraphicsEffectSource = D2DEffect::create(
        "OpaqueFallback",
        CLSID_D2D1Flood,
        vec![pv_rgba(tokens.fallback, 1.0)?],
        vec![],
    )
    .cast()?;

    let composite_bg: IGraphicsEffectSource = D2DEffect::create(
        "CompositeBackdrop",
        CLSID_D2D1Composite,
        vec![pv_u32(D2D1_COMPOSITE_MODE_SOURCE_OVER.0 as u32)?],
        vec![fallback_flood, backdrop_param],
    )
    .cast()?;

    let blur: IGraphicsEffectSource = D2DEffect::create(
        "Blur",
        CLSID_D2D1GaussianBlur,
        vec![
            pv_f32(ACRYLIC_BLUR_SIGMA)?,
            pv_u32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?,
            pv_u32(D2D1_BORDER_MODE_HARD.0 as u32)?,
        ],
        vec![composite_bg],
    )
    .cast()?;

    // Direct2D's `CLSID_D2D1Blend` swaps `COLOR` (22) and `LUMINOSITY` (23)
    // (documented in Microsoft's WinUI `AcrylicBrush.cpp`):
    // mode 22 applies foreground luminosity while keeping background hue/sat;
    // mode 23 applies foreground tint color.
    let lum_flood: IGraphicsEffectSource = D2DEffect::create(
        "LuminosityColor",
        CLSID_D2D1Flood,
        vec![pv_rgba(tokens.tint, tokens.luminosity_opacity)?],
        vec![],
    )
    .cast()?;

    let lum_blend: IGraphicsEffectSource = D2DEffect::create(
        "LuminosityBlend",
        CLSID_D2D1Blend,
        vec![pv_u32(D2D1_BLEND_MODE_COLOR.0 as u32)?],
        vec![blur, lum_flood],
    )
    .cast()?;

    let tint_flood: IGraphicsEffectSource = D2DEffect::create(
        "TintColor",
        CLSID_D2D1Flood,
        vec![pv_rgba(tokens.tint, tokens.tint_opacity)?],
        vec![],
    )
    .cast()?;

    let final_effect = D2DEffect::create(
        "TintBlend",
        CLSID_D2D1Blend,
        vec![pv_u32(D2D1_BLEND_MODE_LUMINOSITY.0 as u32)?],
        vec![lum_blend, tint_flood],
    );

    let factory = compositor.CreateEffectFactory(&final_effect)?;
    let effect_brush = factory.CreateBrush()?;
    effect_brush.SetSourceParameter(&HSTRING::from("Backdrop"), &host_backdrop)?;
    effect_brush.cast()
}

unsafe extern "system" fn cleanup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `hwnd` is a live window with `ORIG_WNDPROC_PROP` installed on this UI thread.
    unsafe {
        let raw = GetPropW(hwnd, ORIG_WNDPROC_PROP).0 as usize;
        let orig: WNDPROC = if raw == 0 {
            None
        } else {
            Some(std::mem::transmute::<
                usize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(raw))
        };
        if msg == WM_NCDESTROY {
            detach(hwnd);
            let _ = RemovePropW(hwnd, ORIG_WNDPROC_PROP);
            let current = GetWindowLongPtrW(hwnd, GWLP_WNDPROC) as usize;
            if raw != 0 && current == cleanup_wndproc as *const () as usize {
                let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, raw as isize);
            }
        }
        if orig.is_some() {
            CallWindowProcW(orig, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

fn install_cleanup_hook(hwnd: HWND) {
    // SAFETY: `hwnd` belongs to the live GPUI window on this UI thread.
    unsafe {
        if !GetPropW(hwnd, ORIG_WNDPROC_PROP).0.is_null() {
            return;
        }
        let prev = SetWindowLongPtrW(
            hwnd,
            GWLP_WNDPROC,
            cleanup_wndproc as *const () as usize as isize,
        );
        if prev != 0 && SetPropW(hwnd, ORIG_WNDPROC_PROP, Some(HANDLE(prev as *mut _))).is_err() {
            let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, prev);
        }
    }
}

/// Attach or update a `Windows.UI.Composition` Acrylic backdrop in the non-topmost
/// visual tree slot behind GPUI's topmost swapchain visual.
pub(super) fn apply(hwnd: HWND, tokens: AcrylicTokens) -> bool {
    let Ok(compositor) = ensure_compositor() else {
        return false;
    };
    let Ok(brush) = build_acrylic_brush(&compositor, tokens) else {
        return false;
    };
    let key = hwnd.0 as isize;
    HOSTS.with(|hosts| {
        let mut hosts = hosts.borrow_mut();
        if let Some(existing) = hosts.get(&key) {
            return existing.visual.SetBrush(&brush).is_ok();
        }
        let Ok(interop) = compositor.cast::<ICompositorDesktopInterop>() else {
            return false;
        };
        // GPUI attaches its DirectX swapchain with `CreateTargetForHwnd(hwnd, true)`.
        // `is_topmost = false` claims the background slot directly behind GPUI's UI.
        // SAFETY: `hwnd` is a live top-level window on the UI thread.
        let Ok(target) = (unsafe { interop.CreateDesktopWindowTarget(hwnd, false) }) else {
            return false;
        };
        let Ok(visual) = compositor.CreateSpriteVisual() else {
            let _ = target.Close();
            return false;
        };
        if visual
            .SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })
            .is_err()
            || visual.SetBrush(&brush).is_err()
            || target.SetRoot(&visual).is_err()
        {
            let _ = target.SetRoot(None);
            let _ = target.Close();
            let _ = visual.Close();
            return false;
        }
        install_cleanup_hook(hwnd);
        hosts.insert(key, CompositionHost { target, visual });
        true
    })
}

/// Detach and close any `Windows.UI.Composition` backdrop attached to `hwnd`.
pub(super) fn detach(hwnd: HWND) {
    let key = hwnd.0 as isize;
    HOSTS.with(|hosts| {
        if let Some(host) = hosts.borrow_mut().remove(&key) {
            host.close();
        }
    });
}
