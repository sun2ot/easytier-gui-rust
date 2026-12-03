use std::sync::{
    Arc, Mutex, Once, OnceLock, Weak,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};

use anyhow::{Context as _, Result};
use eframe::egui::{Context, ViewportCommand, ViewportId};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent, TrayIconId,
    menu::{Menu, MenuEvent, MenuId, MenuItem},
};

use crate::i18n::I18n;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Quit,
}

type NativeWake = Arc<dyn Fn(TrayAction) -> Result<()> + Send + Sync>;

struct EventBridge {
    show_id: MenuId,
    quit_id: MenuId,
    icon_id: TrayIconId,
    actions: Sender<TrayAction>,
    ctx: Context,
    native_wake: NativeWake,
    active: AtomicBool,
}

impl EventBridge {
    fn dispatch(&self, action: TrayAction) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        // Queue the action before generating any native messages. A synchronous
        // restore may already trigger an update on some windowing backends.
        if self.actions.send(action).is_err() {
            return;
        }
        if let Err(error) = (self.native_wake)(action) {
            tracing::error!(%error, ?action, "Cannot wake the application from the tray");
        }
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }

    fn on_menu(&self, event: MenuEvent) {
        if event.id == self.quit_id {
            self.dispatch(TrayAction::Quit);
        } else if event.id == self.show_id {
            self.dispatch(TrayAction::Show);
        }
    }

    fn on_icon(&self, event: TrayIconEvent) {
        if event.id() != &self.icon_id {
            return;
        }
        if matches!(
            event,
            TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
                | TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
        ) {
            self.dispatch(TrayAction::Show);
        }
    }
}

// tray-icon/muda install their handlers once per process. Route those handlers
// through a weak target so they never retain a destroyed window or egui context.
static TARGET: OnceLock<Mutex<Weak<EventBridge>>> = OnceLock::new();
static INSTALL_HANDLERS: Once = Once::new();

fn active_bridge() -> Option<Arc<EventBridge>> {
    TARGET.get()?.lock().ok()?.upgrade()
}

fn install_handlers(bridge: &Arc<EventBridge>) {
    *TARGET.get_or_init(Mutex::default).lock().unwrap() = Arc::downgrade(bridge);
    INSTALL_HANDLERS.call_once(|| {
        MenuEvent::set_event_handler(Some(|event| {
            if let Some(bridge) = active_bridge() {
                bridge.on_menu(event);
            }
        }));
        TrayIconEvent::set_event_handler(Some(|event| {
            if let Some(bridge) = active_bridge() {
                bridge.on_icon(event);
            }
        }));
    });
}

pub struct Tray {
    _icon: TrayIcon,
    show: MenuItem,
    quit: MenuItem,
    bridge: Arc<EventBridge>,
    actions: Receiver<TrayAction>,
}

impl Tray {
    pub fn new(tr: &I18n, cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let menu = Menu::new();
        let show = MenuItem::new(tr.t("tray.show"), true, None);
        let quit = MenuItem::new(tr.t("tray.exit"), true, None);
        menu.append(&show)?;
        menu.append(&quit)?;
        let image = image::load_from_memory(include_bytes!("../assets/icon.png"))?.into_rgba8();
        let (width, height) = image.dimensions();
        let icon = Icon::from_rgba(image.into_raw(), width, height)?;
        let native_wake = native_waker(cc)?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("EasyTier GUI · Rust")
            .with_icon(icon)
            .with_menu_on_left_click(false)
            .build()?;
        let (sender, actions) = mpsc::channel();
        let bridge = Arc::new(EventBridge {
            show_id: show.id().clone(),
            quit_id: quit.id().clone(),
            icon_id: tray.id().clone(),
            actions: sender,
            ctx: cc.egui_ctx.clone(),
            native_wake,
            active: AtomicBool::new(true),
        });
        install_handlers(&bridge);
        Ok(Self { _icon: tray, show, quit, bridge, actions })
    }

    pub fn set_language(&mut self, tr: &I18n) {
        self.show.set_text(tr.t("tray.show"));
        self.quit.set_text(tr.t("tray.exit"));
    }

    pub fn poll(&self) -> Option<TrayAction> {
        coalesce(self.actions.try_iter())
    }

    pub fn disable(&self) {
        self.bridge.active.store(false, Ordering::Release);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.disable();
    }
}

fn coalesce(actions: impl IntoIterator<Item = TrayAction>) -> Option<TrayAction> {
    actions.into_iter().fold(None, |pending, action| {
        Some(if pending == Some(TrayAction::Quit) || action == TrayAction::Quit {
            TrayAction::Quit
        } else {
            TrayAction::Show
        })
    })
}

fn native_waker(cc: &eframe::CreationContext<'_>) -> Result<NativeWake> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
            anyhow::bail!("The tray requires the application's Win32 window handle");
        };
        let hwnd = handle.hwnd.get();
        Ok(Arc::new(move |action| wake_hidden_window(hwnd, action)))
    }
    #[cfg(not(windows))]
    {
        let _ = cc;
        Ok(Arc::new(|_| Ok(())))
    }
}

#[cfg(windows)]
fn wake_hidden_window(handle: isize, action: TrayAction) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, SW_RESTORE, SetForegroundWindow, ShowWindow, WM_PAINT,
    };
    let hwnd = handle as windows_sys::Win32::Foundation::HWND;
    unsafe {
        if action == TrayAction::Show {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        // winit's request_redraw uses RedrawWindow, but hidden Win32 windows
        // are not guaranteed to receive its WM_PAINT. Posting the message
        // explicitly lets eframe run one update even while the window is hidden.
        // Quit can therefore execute normal cleanup without flashing the window.
        if PostMessageW(hwnd, WM_PAINT, 0, 0) == 0 {
            return Err(std::io::Error::last_os_error()).context("Cannot wake the hidden window");
        }
    }
    Ok(())
}

pub fn apply_action(ctx: &Context, quitting: &mut bool, action: TrayAction) {
    match action {
        TrayAction::Quit => {
            *quitting = true;
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
        TrayAction::Show if !*quitting => {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(true));
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        }
        TrayAction::Show => {}
    }
}

pub fn handle_close_request(ctx: &Context, has_tray: bool, quitting: bool) {
    if ctx.input(|input| input.viewport().close_requested()) && has_tray && !quitting {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{RawInput, ViewportEvent};

    fn bridge() -> (Arc<EventBridge>, Receiver<TrayAction>, Arc<Mutex<Vec<TrayAction>>>) {
        let (sender, receiver) = mpsc::channel();
        let wakes = Arc::new(Mutex::new(Vec::new()));
        let native_wakes = wakes.clone();
        let bridge = Arc::new(EventBridge {
            show_id: MenuId::new("test-show"),
            quit_id: MenuId::new("test-quit"),
            icon_id: TrayIconId::new("test-icon"),
            actions: sender,
            ctx: Context::default(),
            native_wake: Arc::new(move |action| {
                native_wakes.lock().unwrap().push(action);
                Ok(())
            }),
            active: AtomicBool::new(true),
        });
        (bridge, receiver, wakes)
    }

    fn icon_click(id: &str, button: MouseButton, state: MouseButtonState) -> TrayIconEvent {
        TrayIconEvent::Click {
            id: TrayIconId::new(id),
            position: tray_icon::dpi::PhysicalPosition::new(0.0, 0.0),
            rect: Default::default(),
            button,
            button_state: state,
        }
    }

    #[test]
    fn menu_actions_wake_without_waiting_for_an_app_update() {
        let (bridge, actions, wakes) = bridge();
        bridge.on_menu(MenuEvent { id: bridge.show_id.clone() });
        bridge.on_menu(MenuEvent { id: bridge.quit_id.clone() });
        assert_eq!(*wakes.lock().unwrap(), [TrayAction::Show, TrayAction::Quit]);
        assert_eq!(coalesce(actions.try_iter()), Some(TrayAction::Quit));
    }

    #[test]
    fn unrelated_menu_ids_right_clicks_and_other_tray_icons_are_ignored() {
        let (bridge, actions, wakes) = bridge();
        bridge.on_menu(MenuEvent { id: MenuId::new("unrelated") });
        bridge.on_icon(icon_click("other-icon", MouseButton::Left, MouseButtonState::Up));
        bridge.on_icon(icon_click("test-icon", MouseButton::Right, MouseButtonState::Up));
        assert!(actions.try_recv().is_err());
        assert!(wakes.lock().unwrap().is_empty());
    }

    #[test]
    fn left_click_and_double_click_request_restore() {
        let (bridge, actions, wakes) = bridge();
        bridge.on_icon(icon_click("test-icon", MouseButton::Left, MouseButtonState::Up));
        bridge.on_icon(TrayIconEvent::DoubleClick {
            id: bridge.icon_id.clone(),
            position: tray_icon::dpi::PhysicalPosition::new(0.0, 0.0),
            rect: Default::default(),
            button: MouseButton::Left,
        });
        assert_eq!(*wakes.lock().unwrap(), [TrayAction::Show, TrayAction::Show]);
        assert_eq!(coalesce(actions.try_iter()), Some(TrayAction::Show));
    }

    #[test]
    fn quit_has_priority_over_pending_show_events() {
        assert_eq!(coalesce([TrayAction::Show, TrayAction::Quit, TrayAction::Show]), Some(TrayAction::Quit));
        assert_eq!(coalesce([]), None);
    }

    #[test]
    fn callbacks_are_disabled_before_the_native_window_is_destroyed() {
        let (bridge, actions, wakes) = bridge();
        bridge.active.store(false, Ordering::Release);
        bridge.on_menu(MenuEvent { id: bridge.quit_id.clone() });
        assert!(actions.try_recv().is_err());
        assert!(wakes.lock().unwrap().is_empty());
    }

    #[test]
    fn quit_from_hidden_window_is_not_converted_back_into_hide() {
        let ctx = Context::default();
        let mut input = RawInput::default();
        input.viewports.get_mut(&ViewportId::ROOT).unwrap().events.push(ViewportEvent::Close);
        let mut quitting = false;
        let output = ctx.run(input, |ctx| {
            apply_action(ctx, &mut quitting, TrayAction::Quit);
            handle_close_request(ctx, true, quitting);
            apply_action(ctx, &mut quitting, TrayAction::Show);
        });
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        assert!(quitting);
        assert!(commands.iter().any(|command| matches!(command, ViewportCommand::Close)));
        assert!(!commands.iter().any(|command| matches!(command, ViewportCommand::CancelClose | ViewportCommand::Visible(_))));
    }

    #[test]
    fn window_close_hides_when_tray_exists_and_restore_clears_minimize() {
        let ctx = Context::default();
        let mut input = RawInput::default();
        input.viewports.get_mut(&ViewportId::ROOT).unwrap().events.push(ViewportEvent::Close);
        let output = ctx.run(input, |ctx| handle_close_request(ctx, true, false));
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        assert!(commands.iter().any(|command| matches!(command, ViewportCommand::CancelClose)));
        assert!(commands.iter().any(|command| matches!(command, ViewportCommand::Visible(false))));

        let output = ctx.run(RawInput::default(), |ctx| apply_action(ctx, &mut false, TrayAction::Show));
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        assert!(commands.iter().any(|command| matches!(command, ViewportCommand::Visible(true))));
        assert!(commands.iter().any(|command| matches!(command, ViewportCommand::Minimized(false))));
        assert!(commands.iter().any(|command| matches!(command, ViewportCommand::Focus)));
    }

    #[cfg(windows)]
    #[test]
    fn native_quit_wakes_a_real_hidden_window_without_showing_it() {
        use windows_sys::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, IsWindowVisible, MSG,
                PM_REMOVE, PeekMessageW, WM_PAINT, WS_OVERLAPPED,
            },
        };
        struct HiddenWindow(HWND);
        impl Drop for HiddenWindow {
            fn drop(&mut self) { unsafe { DestroyWindow(self.0); } }
        }
        let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
        let title = "EasyTier isolated hidden-window test\0".encode_utf16().collect::<Vec<_>>();
        let window = HiddenWindow(unsafe {
            CreateWindowExW(
                0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPED, 0, 0, 16, 16,
                std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null(),
            )
        });
        assert!(!window.0.is_null(), "{}", std::io::Error::last_os_error());
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
        wake_hidden_window(window.0 as isize, TrayAction::Quit).unwrap();
        let mut message: MSG = unsafe { std::mem::zeroed() };
        assert_ne!(unsafe { PeekMessageW(&mut message, window.0, WM_PAINT, WM_PAINT, PM_REMOVE) }, 0);
        assert_eq!(message.message, WM_PAINT);
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
    }
}
