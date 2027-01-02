//! The keyboard, the controllers and the app's hotkeys.

use super::*;

impl RetroForgeApp {
    /// Sample every bindable key once per repaint into
    /// [`Self::input_latch`], then publish the resulting `InputFrame` to
    /// the core thread (module doc). A no-op if no core is loaded — there
    /// is nothing to publish to.
    pub(super) fn poll_input(&mut self, ctx: &egui::Context) {
        // Ticket W15-08: capture real keyboard/pointer activity BEFORE
        // anything below (the gamepad block's `push_nav_events`) adds
        // this frame's pad-synthesized `egui::Event::Key`s to the same
        // queue — `Self::track_input_device`'s doc explains why the
        // ordering is load-bearing.
        let (keyboard_active, mouse_active) = ctx.input(|i| {
            let keyboard = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            let mouse = i.pointer.is_moving() || i.pointer.any_click() || i.pointer.any_pressed();
            (keyboard, mouse)
        });

        // Ticket W23-02: a Controls-screen rebind waiting for a key takes
        // the next key press (Esc cancels) and nothing else sees it.
        if self.controls_waiting.is_some()
            && self.controls_device == crate::controls_panel::Device::Keyboard
        {
            let pressed = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        ..
                    } => Some(*key),
                    _ => None,
                })
            });
            if let Some(key) = pressed {
                self.finish_key_rebind(key);
                ctx.input_mut(|i| i.events.clear());
            }
        }

        // Ticket W2-06: poll every key a binding could name, not W1-07's
        // fixed eight — a user who binds Start to `Q` must have `Q` reach
        // the keymap, and before this the translation dropped it first.
        ctx.input(|input_state| {
            for &key in rf_input::Key::ALL {
                let Some(egui_key) = input_map::egui_key_for(key) else {
                    continue;
                };
                if !input_state.key_down(egui_key) {
                    self.input_latch.key_up(key);
                    continue;
                }
                // A remap in progress swallows the press rather than also
                // feeding it to the game -- otherwise binding Start would
                // press Start at the same moment.
                if let Some((port, button)) = self.awaiting_key.take() {
                    // Ticket W15-06 criterion 2's "vice versa": a game
                    // binding can never claim a key the App namespace
                    // already uses, checked here before `rebind` ever
                    // touches the keymap.
                    if let Some(conflict) =
                        crate::app_bindings::game_key_conflicts_with_app(&self.app_bindings, key)
                    {
                        self.binding_conflict = Some(conflict);
                    } else {
                        self.bindings.keys.rebind(key, port, button);
                        self.pending_binding_save = true;
                        self.binding_conflict = None;
                    }
                    continue;
                }
                self.input_latch.key_down(key);
            }
        });

        // The pads, then the OR: neither input wins, because a player using
        // a pad while a hand rests on the keyboard should not have one
        // silently cancel the other.
        // ONE poll, two consumers. `PadBackend::poll` DRAINS, so calling
        // it once for the emulated ports and again for UI navigation
        // would hand each of them roughly half the events and produce a
        // d-pad that moves the menu on some presses and the game on
        // others. So the events are taken once here and fanned out:
        // `PadRouter::apply` for the ports (what `poll` does internally),
        // and `GamepadNav` for the UI.
        //
        // `mut` even in a build without the `gamepad` feature: the block
        // that would set it true is compiled out entirely there, and the
        // variable still has to exist for the `InputDevice::resolve` call
        // below to compile in that configuration too.
        #[allow(unused_mut)]
        let mut pad_active_this_frame = false;
        #[cfg(feature = "gamepad")]
        if let Some(backend) = self.pad_backend.as_mut() {
            // Fully-qualified: `PadBackend` is not imported in this file,
            // and a `use` inside a cfg block would be dead in a default
            // build. Note this whole block is `#[cfg(feature =
            // "gamepad")]`, so a DEFAULT `cargo build` never type-checks
            // it — verify with `--features gamepad`.
            let events = rf_input::PadBackend::poll(backend);
            pad_active_this_frame = !events.is_empty();
            // Ticket W23-02: a rebind waiting for a pad button takes the
            // next press.
            if self.controls_waiting.is_some()
                && self.controls_device == crate::controls_panel::Device::Controller
            {
                if let Some(button) = events.iter().find_map(|e| match e {
                    rf_input::PadEvent::ButtonDown(_, b) if *b != rf_input::PadButton::Guide => {
                        Some(*b)
                    }
                    _ => None,
                }) {
                    self.finish_pad_rebind(button);
                }
            }
            self.pad_router.apply(&events);
            let actions = self.ui_nav.on_events(&events);
            // Ticket W15-03: `Start` (`NavAction::Menu`) opens the library's
            // context menu on the focused row — chosen over a South
            // long-press because W15-08 (`plan.json`, "Controller-first
            // library") already commits to Start for exactly this, and
            // `Start` produces no `egui::Event` of its own
            // (`ui_nav.rs`'s doc), so it was otherwise dead on arrival in
            // this shell. `library_grid` consumes and clears the flag the
            // same frame.
            if actions.contains(&crate::ui_nav::NavAction::Menu) {
                self.pad_menu_requested = true;
            }
            // Ticket W20-03: Guide, or Select+Start, opens/closes the
            // in-game menu — checked after `apply` so "held" is current.
            if self.show_overlay_menu && actions.contains(&crate::ui_nav::NavAction::Back) {
                self.set_overlay_menu(false);
            } else if crate::ui_nav::menu_requested(&events, |b| self.pad_button_held(b)) {
                self.pad_menu_requested = false;
                self.set_overlay_menu(!self.show_overlay_menu);
            }
            self.push_nav_events(ctx, &actions);
        }

        // Ticket W15-08: fold this frame's three signals into the
        // most-recently-active device. Deliberately AFTER the gamepad
        // block (so `pad_active_this_frame` is known) but built from
        // `keyboard_active`/`mouse_active` captured at the very top of
        // this function (before `push_nav_events` added anything) — see
        // that capture's own comment.
        self.last_active_input = crate::ui_nav::InputDevice::resolve(
            self.last_active_input,
            keyboard_active,
            mouse_active,
            pad_active_this_frame,
        );

        // Auto-repeat is wall-clock, not per-frame — see `last_nav_tick`.
        let now = std::time::Instant::now();
        let dt = self
            .last_nav_tick
            .map_or(std::time::Duration::ZERO, |prev| now - prev);
        self.last_nav_tick = Some(now);
        let repeated = self.ui_nav.tick(dt);
        self.push_nav_events(ctx, &repeated);
        if let Some(core) = &self.core {
            let mut frame = self.input_latch.sample(&self.bindings.keys);
            let pads = self.pad_router.sample(&self.bindings.pads);
            for (port, bits) in frame.ports.iter_mut().enumerate() {
                *bits |= pads.ports[port];
            }
            // Ticket W23-01: an SNES takes its own twelve-button word on
            // port 1 — never the NES bits, whose layout would land on the
            // SNES's A/X/L/R.
            if self.console_label == "SNES" {
                let latch = &self.input_latch;
                frame.ports[0] = self
                    .snes_bindings
                    .sample(|k| latch.is_held(k), |b| self.pad_button_held(b));
                frame.ports[1] = 0;
            }
            // Ticket W20-15: what the input display shows — exactly the
            // bits handed to the core, not a re-reading of the keyboard.
            self.last_input_bits = frame.ports[0];
            core.input.store(frame);
        }

        if std::mem::take(&mut self.pending_binding_save) {
            self.save_bindings();
        }
    }

    /// Ticket W15-06 (`docs/design/UX_WAVE_15.md` §6): capture an App
    /// remap in progress, or otherwise fire whichever of the five App
    /// hotkeys the user is pressing/holding.
    ///
    /// A separate poll from [`Self::poll_input`], not folded into it:
    /// that loop drives `rf_input::Key::ALL` (the game namespace only),
    /// and an App key like `F5` has no `rf_input::Key` variant to iterate
    /// over in the first place (`crate::app_bindings`'s module doc).
    pub(super) fn poll_app_hotkeys(&mut self, ctx: &egui::Context) {
        if let Some(action) = self.awaiting_app_key {
            let pressed = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key, pressed: true, ..
                    } => Some(*key),
                    _ => None,
                })
            });
            if let Some(key) = pressed {
                if let Some(conflict) =
                    crate::app_bindings::key_conflicts_with_game(&self.bindings, key)
                {
                    self.binding_conflict = Some(conflict);
                } else {
                    self.app_bindings.bind_key(key, action);
                    self.binding_conflict = None;
                    self.save_app_bindings();
                }
                self.awaiting_app_key = None;
            }
            // A remap capture swallows the keystroke here too — the same
            // reason `poll_input`'s own capture does: pressing the new
            // Screenshot key must not also take a screenshot the instant
            // it is bound.
            return;
        }

        // W22-08: Space pauses and resumes in play, as FRONTEND_UI §3.2
        // has said since W20-03 — never while a menu, window or text field
        // has the keyboard, and never when the player bound Space to a
        // game button.
        if self.core.is_some()
            && !self.show_overlay_menu
            && !self.any_window_open()
            && !ctx.text_edit_focused()
            && crate::app_bindings::key_conflicts_with_game(&self.bindings, egui::Key::Space)
                .is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Space))
        {
            if self.running && self.ra_hardcore_on {
                // Ticket W41-05: rcheevos may say "not yet"; `RaPaused` flips `running`.
                self.send_command(CoreCommand::RaTryPause);
            } else if self.running {
                self.send_command(CoreCommand::Pause);
                self.running = false;
            } else {
                self.send_command(CoreCommand::Resume);
                self.running = true;
            }
            // Either way the menu no longer owns this pause.
            self.menu_paused_game = false;
        }

        let save_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::SaveState);
        let load_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::LoadState);
        let shot_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Screenshot);
        let ff_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::FastForward);
        let peek_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::HoldToPeek);
        let fullscreen_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Fullscreen);
        // Ticket W20-04: F11 (remappable) or the macOS convention
        // Cmd+Ctrl+F (fixed, like the platform's own menu shortcut).
        let fullscreen_pressed = ctx.input(|i| {
            fullscreen_key.is_some_and(|k| i.key_pressed(k))
                || (i.modifiers.mac_cmd && i.modifiers.ctrl && i.key_pressed(egui::Key::F))
        }) || self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::Fullscreen)
            .is_some_and(|b| self.pad_button_held(b) && !self.fullscreen_pad_was_held);
        self.fullscreen_pad_was_held = self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::Fullscreen)
            .is_some_and(|b| self.pad_button_held(b));
        if fullscreen_pressed {
            self.toggle_fullscreen(ctx);
        }
        let rewind_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Rewind);
        let rewind_down = rewind_key.is_some_and(|k| ctx.input(|i| i.key_down(k)))
            || self
                .app_bindings
                .pad_for(crate::app_bindings::AppAction::Rewind)
                .is_some_and(|b| self.pad_button_held(b));
        self.update_rewind(rewind_down, ctx);
        let record_key = self
            .app_bindings
            .key_for(crate::app_bindings::AppAction::Record);
        if record_key.is_some_and(|k| ctx.input(|i| i.key_pressed(k))) {
            self.toggle_recording(ctx);
        }

        // One-shot actions use `key_pressed` (the edge) — `key_down`
        // would save/load/screenshot on every frame the key stays down.
        // The two "(hold)" actions use `key_down`, and their EFFECT is
        // applied only on a transition below, for the same reason.
        let (save_pressed, load_pressed, shot_pressed, ff_key_down, peek_key_down) =
            ctx.input(|i| {
                (
                    save_key.is_some_and(|k| i.key_pressed(k)),
                    load_key.is_some_and(|k| i.key_pressed(k)),
                    shot_key.is_some_and(|k| i.key_pressed(k)),
                    ff_key.is_some_and(|k| i.key_down(k)),
                    peek_key.is_some_and(|k| i.key_down(k)),
                )
            });

        let ff_pad = self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::FastForward);
        let peek_pad = self
            .app_bindings
            .pad_for(crate::app_bindings::AppAction::HoldToPeek);
        let ff_down = ff_key_down || ff_pad.is_some_and(|b| self.pad_button_held(b));
        let peek_down = peek_key_down || peek_pad.is_some_and(|b| self.pad_button_held(b));

        if save_pressed {
            let slot = self
                .active_slot
                .unwrap_or(crate::state_slots::SlotId::Numbered(1));
            self.save_to_slot(slot, ctx);
        }
        if load_pressed {
            let slot = self
                .active_slot
                .unwrap_or(crate::state_slots::SlotId::Numbered(1));
            self.load_from_slot(slot);
        }
        if shot_pressed {
            // Deferred to the next frame, same as the Enhance workspace's
            // own Screenshot button (`Self::enhance_window`'s comment):
            // with compare off, no buffers are kept, so the first frame
            // that has them is the next one.
            self.screenshot_pending = true;
            self.status = "Screenshot: capturing next frame\u{2026}".to_string();
        }

        if ff_down != self.fast_forward_held {
            self.fast_forward_held = ff_down;
            self.send_command(CoreCommand::SetPacingEnabled(!ff_down));
        }
        // Ticket W20-12: while held, ONE keyed OSD card (refreshed each
        // frame, so it stays up and fades shortly after release) — it
        // replaces the status bar's "FF" chip.
        if ff_down && self.core.is_some() {
            self.osd.push_card(
                crate::toast::ToastKind::Info,
                format!("{} Fast-forward", egui_phosphor::regular::FAST_FORWARD),
                None,
                Some("fast-forward"),
                ctx,
            );
        }
        self.peek_key_held = peek_down;
    }

    /// Whether `button` is currently held on any connected pad.
    ///
    /// `rf_input::PadRouter` (crates/rf-input, outside this ticket's write
    /// scope) keeps its per-pad `held` set private and exposes it only
    /// through [`rf_input::PadRouter::buttons`], which needs a
    /// [`rf_input::PadMap`] to translate into NES-button bits. A
    /// throwaway one-entry map is the public-API way to ask the question
    /// this needs without reaching into that private state.
    pub(super) fn pad_button_held(&self, button: rf_input::PadButton) -> bool {
        let mut probe = rf_input::PadMap::new();
        probe.bind(button, rf_input::NesButton::A);
        let bit = 1u16 << rf_input::NesButton::A.bit();
        (0..rf_core_api::MAX_INPUT_PORTS)
            .any(|port| self.pad_router.buttons(port, &probe) & bit != 0)
    }

    /// Push navigation actions into egui as real input events.
    ///
    /// **They go through `RawInput`, not through a bespoke focus model**,
    /// which is the whole reason this tier works: egui's own focus is
    /// what AccessKit reports, so a gamepad that drives it is visible to
    /// a screen reader and to the headless harness alike. A parallel
    /// model would have been more code, invisible to the accessibility
    /// tree, and free to drift from what the keyboard does.
    ///
    /// A repaint is requested only when something actually happened —
    /// asking every frame would keep the UI awake on an idle pad.
    pub(super) fn push_nav_events(
        &mut self,
        ctx: &egui::Context,
        actions: &[crate::ui_nav::NavAction],
    ) {
        if actions.is_empty() {
            return;
        }
        let events = crate::ui_nav::GamepadNav::events_for(actions);
        if events.is_empty() {
            return;
        }
        ctx.input_mut(|i| i.events.extend(events));
        ctx.request_repaint();
    }
}
