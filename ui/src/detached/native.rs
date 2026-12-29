//! A move of an immediate viewport normally requests a repaint of its parent,
//! including layout and presentation of every other viewport. On Windows this
//! happens on the same thread as the native title-bar drag.
use eframe::{EframeWinitApplication, UserEvent};
use std::{cell::Cell, time::Instant};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::WindowId,
};

pub(crate) fn run_native(
    name: &str,
    mut options: eframe::NativeOptions,
    create: eframe::AppCreator<'static>,
) -> eframe::Result {
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    if let Some(configure) = options.event_loop_builder.take() {
        configure(&mut builder);
    }
    let event_loop = builder.build()?;
    let root = Cell::new(None);
    let app = eframe::create_native(
        name,
        options,
        Box::new(|cc| {
            let app = create(cc)?;
            root.set(cc.winit_window().map(|w| w.id()));
            Ok(app)
        }),
        &event_loop,
    );
    event_loop.run_app(&mut DesktopEvents { app, root: &root })?;
    // create_native forwards event-loop errors, but doesn't return an error
    // if graphics initialization failed before calling our app creator.
    if root.get().is_none() {
        return Err(eframe::Error::AppCreation(
            "Could not initialize the desktop window".into(),
        ));
    }
    Ok(())
}

struct DesktopEvents<'a> {
    app: EframeWinitApplication<'a>,
    root: &'a Cell<Option<WindowId>>,
}

pub(super) fn forward(
    root: Option<WindowId>,
    window: WindowId,
    event: &WindowEvent,
    flow: ControlFlow,
) -> bool {
    if matches!(event, WindowEvent::Moved(_)) && root.is_some_and(|id| window != id) {
        // egui-winit reads the current outer rect and DPI directly before
        // each UI pass. Let a scheduled frame sample all intermediate moves
        // at once. The Win32 modal loop can delay winit's normal timer wakeup.
        // Keep the event if the timer is due or no frame is scheduled.
        return !matches!(flow, ControlFlow::WaitUntil(due) if due > Instant::now());
    }
    true
}

impl ApplicationHandler<UserEvent> for DesktopEvents<'_> {
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if forward(self.root.get(), id, &event, el.control_flow()) {
            self.app.window_event(el, id, event);
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.app.resumed(el);
    }

    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        self.app.new_events(el, cause);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        self.app.user_event(el, event);
    }

    fn device_event(&mut self, el: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.app.device_event(el, id, event);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.app.about_to_wait(el);
    }

    fn suspended(&mut self, el: &ActiveEventLoop) {
        self.app.suspended(el);
    }

    fn exiting(&mut self, el: &ActiveEventLoop) {
        self.app.exiting(el);
    }

    fn memory_warning(&mut self, el: &ActiveEventLoop) {
        self.app.memory_warning(el);
    }
}
