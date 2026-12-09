//! Headless egui runs for UI tests: frames with a fixed screen size and simulated input.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Ui, Vec2};

pub struct Harness {
    pub ctx: egui::Context,
    screen: Vec2,
    time: f64,
}

impl Harness {
    pub fn new(screen: Vec2) -> Self {
        let ctx = egui::Context::default();
        crate::ui::fonts::install(&ctx);
        crate::ui::theme::apply_theme(&ctx);
        Harness { ctx, screen, time: 0.0 }
    }

    fn input(&mut self, events: Vec<Event>) -> RawInput {
        self.time += 1.0 / 60.0;
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen)),
            time: Some(self.time),
            events,
            ..Default::default()
        }
    }

    /// One whole-window frame (for code that lays out its own panels).
    pub fn run(&mut self, events: Vec<Event>, mut add: impl FnMut(&egui::Context)) {
        let input = self.input(events);
        let _ = self.ctx.run(input, |ctx| add(ctx));
    }

    /// One frame with `add` inside a central panel.
    pub fn frame_with(&mut self, events: Vec<Event>, mut add: impl FnMut(&mut Ui)) {
        self.run(events, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| add(ui));
        });
    }

    pub fn frame(&mut self, add: impl FnMut(&mut Ui)) {
        self.frame_with(Vec::new(), add);
    }

    /// Draws `add` once to learn where to click (its return value), then clicks there over
    /// the next frames: move, press, release.
    pub fn click_after(&mut self, mut add: impl FnMut(&mut Ui) -> Pos2) {
        let mut at = Pos2::ZERO;
        self.frame(|ui| at = add(ui));
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for events in [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![]] {
            self.frame_with(events, |ui| {
                add(ui);
            });
        }
    }

    /// One frame in which `key` is pressed.
    pub fn press_key(&mut self, key: Key, add: impl FnMut(&mut Ui)) {
        let events = vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }];
        self.frame_with(events, add);
    }
}
