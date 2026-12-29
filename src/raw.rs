use pulse_ui::egui::{Context, CursorIcon, ViewportCommand, vec2, viewport::CursorGrab};
use std::{cell::RefCell, io, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Input::{KeyboardAndMouse::GetFocus, *},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

use crate::room::Packet;

pub enum Event {
    Mouse(Packet),
    Removed(usize),
    Paused(&'static str),
}

struct Sink {
    ctx: Context,
    events: Vec<Event>,
    previous: Option<RAWINPUTDEVICE>,
}

// Subclass callbacks and eframe both run on the owner thread of Duo's one HWND.
// No pointer into a movable/dropped App is ever passed to Windows.
thread_local! {
    static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };
}

fn mouse(hwnd: HWND, flags: u32) -> RAWINPUTDEVICE {
    RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: flags,
        hwndTarget: hwnd,
    }
}

fn register(device: RAWINPUTDEVICE) -> io::Result<()> {
    if unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

// Windows permits only one mouse target per process. Restore winit's original registration.
fn previous_mouse() -> io::Result<RAWINPUTDEVICE> {
    let mut count = 0;
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    let n = unsafe { GetRegisteredRawInputDevices(ptr::null_mut(), &mut count, size) };
    if n == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    if count != 0 {
        let mut devices = vec![RAWINPUTDEVICE::default(); count as usize];
        let n = unsafe { GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, size) };
        if n == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        if let Some(previous) = devices
            .into_iter()
            .find(|d| d.usUsagePage == 1 && d.usUsage == 2)
        {
            return Ok(previous);
        }
    }
    Ok(mouse(ptr::null_mut(), RIDEV_REMOVE))
}

fn focused(hwnd: HWND) -> bool {
    !hwnd.is_null() && unsafe { GetForegroundWindow() == hwnd && GetFocus() == hwnd }
}

fn packet(lparam: LPARAM) -> io::Result<Option<Packet>> {
    let mut input = RAWINPUT::default();
    let mut len = size_of::<RAWINPUT>() as u32;
    let read = unsafe {
        GetRawInputData(
            lparam as HRAWINPUT,
            RID_INPUT,
            (&raw mut input).cast(),
            &mut len,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    if read < (size_of::<RAWINPUTHEADER>() + size_of::<RAWMOUSE>()) as u32
        || input.header.dwType != RIM_TYPEMOUSE
        || input.header.hDevice.is_null()
    {
        return Ok(None);
    }
    // The checked type and byte count above select the mouse member of RAWINPUT's union.
    let data = unsafe { input.data.mouse };
    let buttons = unsafe { data.Anonymous.Anonymous };
    let pressed = |mask| u32::from(buttons.usButtonFlags) & mask != 0;
    Ok(Some(Packet {
        device: input.header.hDevice as usize,
        movement: vec2(data.lLastX as f32, data.lLastY as f32),
        absolute: data.usFlags & MOUSE_MOVE_ABSOLUTE != 0,
        pressed: pressed(RI_MOUSE_LEFT_BUTTON_DOWN),
        released: pressed(RI_MOUSE_LEFT_BUTTON_UP),
        cycle: pressed(RI_MOUSE_RIGHT_BUTTON_DOWN),
        undo: pressed(RI_MOUSE_MIDDLE_BUTTON_DOWN),
        wheel: if pressed(RI_MOUSE_WHEEL) {
            (buttons.usButtonData as i16) as f32 / 120.
        } else {
            0.
        },
    }))
}

impl Sink {
    fn restore(&mut self) {
        if let Some(previous) = self.previous.take() {
            if register(previous).is_err() {
                let _ = register(mouse(ptr::null_mut(), RIDEV_REMOVE));
            }
            // Release confinement immediately, even if the minimized window won't repaint.
            unsafe {
                ClipCursor(ptr::null());
            }
        }
    }

    fn push(&mut self, event: Event) {
        let event = if self.events.len() >= 8192 {
            Event::Paused("Input paused because the window fell behind. Start again to re-pair.")
        } else {
            event
        };
        if matches!(event, Event::Paused(_)) {
            self.restore();
            self.events.clear();
        }
        let wake = self.events.is_empty();
        self.events.push(event);
        if wake {
            self.ctx.request_repaint();
        }
    }
}

unsafe extern "system" fn window_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if matches!(
        message,
        WM_INPUT | WM_INPUT_DEVICE_CHANGE | WM_KILLFOCUS | WM_NCDESTROY | WM_ACTIVATEAPP
    ) {
        SINK.with(|slot| {
            let Ok(mut slot) = slot.try_borrow_mut() else {
                return;
            };
            let Some(sink) = slot.as_mut().filter(|s| s.previous.is_some()) else {
                return;
            };
            if matches!(message, WM_KILLFOCUS | WM_NCDESTROY)
                || (message == WM_ACTIVATEAPP && wparam == 0)
                || !focused(hwnd)
            {
                sink.push(Event::Paused(
                    "Duo lost focus. Start again to re-pair the mice.",
                ));
            } else if message == WM_INPUT && wparam as u32 == RIM_INPUT {
                match packet(lparam) {
                    Ok(Some(packet)) => sink.push(Event::Mouse(packet)),
                    Ok(None) => {}
                    Err(_) => sink.push(Event::Paused(
                        "Could not read the mouse. Check the connection and restart pairing.",
                    )),
                }
            } else if message == WM_INPUT_DEVICE_CHANGE && wparam as u32 == GIDC_REMOVAL {
                sink.push(Event::Removed(lparam as usize));
            }
        });
    }
    if message == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(window_message), id);
        }
    }
    // Foreground WM_INPUT must still reach DefWindowProc for system cleanup.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

pub struct Capture {
    hwnd: HWND,
    ctx: Context,
}

impl Capture {
    pub fn start(hwnd: isize, ctx: &Context) -> io::Result<Self> {
        let hwnd = hwnd as HWND;
        if !focused(hwnd) {
            return Err(io::Error::other(
                "Bring Duo to the foreground before pairing.",
            ));
        }
        let previous = previous_mouse()?;
        if unsafe { SetWindowSubclass(hwnd, Some(window_message), 1, 0) } == 0 {
            return Err(io::Error::other("Cannot receive input on this window."));
        }
        // Only this window, never a background sink. Suppress the merged legacy pointer
        // in Duo while drawing, so two independent presses cannot also click normal UI.
        if let Err(e) = register(mouse(
            hwnd,
            RIDEV_DEVNOTIFY | RIDEV_NOLEGACY | RIDEV_CAPTUREMOUSE,
        )) {
            unsafe {
                RemoveWindowSubclass(hwnd, Some(window_message), 1);
            }
            return Err(e);
        }
        SINK.with(|slot| {
            slot.replace(Some(Sink {
                ctx: ctx.clone(),
                events: Vec::new(),
                previous: Some(previous),
            }));
        });
        ctx.send_viewport_cmd(ViewportCommand::CursorGrab(CursorGrab::Confined));
        ctx.send_viewport_cmd(ViewportCommand::CursorVisible(false));
        ctx.set_cursor_icon(CursorIcon::None);
        Ok(Self {
            hwnd,
            ctx: ctx.clone(),
        })
    }

    pub fn drain(&self) -> Vec<Event> {
        if !focused(self.hwnd) {
            return vec![Event::Paused(
                "Duo lost focus. Start again to re-pair the mice.",
            )];
        }
        SINK.with(|slot| {
            slot.borrow_mut()
                .as_mut()
                .map(|sink| std::mem::take(&mut sink.events))
                .unwrap_or_default()
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(window_message), 1);
        }
        if let Some(mut sink) = SINK.with(RefCell::take) {
            sink.restore();
        }
        self.ctx
            .send_viewport_cmd(ViewportCommand::CursorGrab(CursorGrab::None));
        self.ctx
            .send_viewport_cmd(ViewportCommand::CursorVisible(true));
        self.ctx.set_cursor_icon(CursorIcon::Default);
    }
}
