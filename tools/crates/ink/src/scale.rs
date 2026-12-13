//! Exact display scaling: a surface drawn at the screen's own scale (1.25, 1.5,
//! 1.6...), pixel for pixel.
//!
//! The core protocol only knows whole scales, so at 1.5 a client draws at 2 and the
//! compositor shrinks the frame: soft text, uneven hairlines and 78% more pixels
//! than the screen shows. With wp_fractional_scale_v1 the compositor names the
//! exact scale, the frame is drawn at that size and wp_viewport maps it back to
//! the surface's logical size. A compositor without them gets the whole scale.
//!
//! An app binds a [`Scaler`] once, makes a [`Scale`] per surface, and implements
//! [`Scaled`] to redraw when the scale changes.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, Proxy, QueueHandle, globals::GlobalList, protocol::wl_surface::WlSurface,
};
use smithay_client_toolkit::reexports::protocols::wp::{
    fractional_scale::v1::client::{
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1 as Manager,
        wp_fractional_scale_v1::{Event, WpFractionalScaleV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

/// Told when a surface's exact scale changes, to draw it again.
pub trait Scaled {
    fn rescaled(&mut self, surface: &WlSurface);
}

/// User data of the globals and viewports, which send no events.
pub struct Global;

/// User data of a surface's fractional scale: the scale in 120ths, 0 until known.
pub struct Exact(WlSurface, Arc<AtomicU32>);

/// The two globals, bound once per connection.
pub struct Scaler(Option<(Manager, WpViewporter)>);

impl Scaler {
    pub fn bind<D>(g: &GlobalList, qh: &QueueHandle<D>) -> Self
    where
        D: Dispatch<Manager, Global> + Dispatch<WpViewporter, Global> + 'static,
    {
        Self(
            g.bind(qh, 1..=1, Global)
                .ok()
                .zip(g.bind(qh, 1..=1, Global).ok()),
        )
    }

    /// Follow `surface`'s scale.
    pub fn surface<D>(&self, surface: &WlSurface, qh: &QueueHandle<D>) -> Scale
    where
        D: Dispatch<WpFractionalScaleV1, Exact> + Dispatch<WpViewport, Global> + 'static,
    {
        let exact = Arc::new(AtomicU32::new(0));
        let vp = self.0.as_ref().map(|(m, v)| {
            let f = m.get_fractional_scale(surface, qh, Exact(surface.clone(), exact.clone()));
            (v.get_viewport(surface, qh, Global), f)
        });
        Scale {
            whole: 1,
            exact,
            vp,
        }
    }
}

/// One surface's scale; the default is 1 until the surface exists.
#[derive(Default)]
pub struct Scale {
    whole: i32,
    exact: Arc<AtomicU32>,
    vp: Option<(WpViewport, WpFractionalScaleV1)>,
}

impl Scale {
    /// The whole scale from `scale_factor_changed`, used until an exact one arrives.
    pub fn whole(&mut self, f: i32) {
        self.whole = f.max(1);
    }

    /// Device pixels per logical pixel.
    pub fn get(&self) -> f32 {
        match self.exact.load(Ordering::Relaxed) {
            0 => self.whole.max(1) as f32,
            n => n as f32 / 120.0,
        }
    }

    /// The buffer size for a `w` x `h` logical surface (rounded half away from
    /// zero, as the protocol asks).
    pub fn px(&self, w: i32, h: i32) -> (i32, i32) {
        let f = self.get();
        ((w as f32 * f).round() as i32, (h as f32 * f).round() as i32)
    }

    /// Before attaching a buffer from [`Scale::px`]: tell the compositor its
    /// logical size.
    pub fn set(&self, surface: &WlSurface, w: i32, h: i32) {
        match (&self.vp, self.exact.load(Ordering::Relaxed)) {
            (Some((vp, _)), n) if n > 0 => {
                surface.set_buffer_scale(1);
                vp.set_destination(w, h);
            }
            (vp, _) => {
                if let Some((vp, _)) = vp {
                    vp.set_destination(-1, -1);
                }
                surface.set_buffer_scale(self.whole.max(1));
            }
        }
    }
}

impl Drop for Scale {
    fn drop(&mut self) {
        if let Some((vp, f)) = self.vp.take() {
            vp.destroy();
            f.destroy();
        }
    }
}

impl<D> Dispatch2<WpFractionalScaleV1, D> for Exact
where
    D: Scaled,
{
    fn event(
        &self,
        s: &mut D,
        _: &WpFractionalScaleV1,
        e: Event,
        _: &Connection,
        _: &QueueHandle<D>,
    ) {
        if let Event::PreferredScale { scale } = e
            && self.1.swap(scale, Ordering::Relaxed) != scale
            && self.0.is_alive()
        {
            s.rescaled(&self.0);
        }
    }
}

macro_rules! silent {
    ($($i:ty),*) => {$(
        impl<D> Dispatch2<$i, D> for Global {
            fn event(&self, _: &mut D, _: &$i, _: <$i as Proxy>::Event, _: &Connection, _: &QueueHandle<D>) {}
        }
    )*};
}
silent!(Manager, WpViewporter, WpViewport);
