//! The library: shelves, cards, art and scans.

use super::*;

impl RetroForgeApp {
    /// **The library home** (ticket W10-03; `docs/design/FRONTEND_UI.md`
    /// §3.1, and §2's information architecture, which puts Library at the
    /// root: *Library (home) → Play view → Workspaces*).
    ///
    /// Until W10-03 this was a floating window behind a checkbox, and the
    /// app booted to an empty play area with one sentence in it. The
    /// scanning, hash identity and the three first-run states were all
    /// already here and unchanged — this ticket moved **where they live**,
    /// not what they do.
    ///
    /// The three states stay distinct, and that is the point design review
    /// G-21 forced: "no folders configured" and "folders with nothing in
    /// them" are different facts, and an empty grid that says neither is
    /// the bug. [`crate::library::first_run_state`] decides which, so the
    /// rule is unit-tested rather than only rendered.
    ///
    /// Returns the ROM to open, if the user picked one.
    pub(super) fn library_home(&mut self, ui: &mut egui::Ui) {
        if self.library.is_none() {
            self.rescan_library();
        }
        // Ticket W14-02: a first scan of a real collection takes seconds,
        // and an empty grid during it would render as "no games found" —
        // which is a different fact, and the one G-21 forced this screen
        // to keep straight.
        if self.library.is_none() && self.library_scan_in_flight() {
            ui.ctx().request_repaint();
            Self::home_empty(ui, "Scanning your ROM folders\u{2026}", |ui| {
                ui.add(readout(
                    egui::RichText::new(
                        "Every file is read once and identified by hashing it. The result is \
                         remembered, so this is only slow the first time.",
                    )
                    .weak(),
                ));
                ui.add_space(10.0);
                ui.spinner();
            });
            return;
        }
        let library = self.library.clone().unwrap_or_default();
        let state = crate::library::first_run_state(&self.library_roots, &library);
        let mut rescan = false;
        let mut resume_request: Option<(std::path::PathBuf, Option<crate::state_slots::SlotId>)> =
            None;
        let mut to_play: Option<std::path::PathBuf> = None;

        match &state {
            crate::library::FirstRunState::NoRootsConfigured => {
                Self::home_empty(ui, "No ROM folders yet", |ui| {
                    ui.add(readout(egui::RichText::new(
                        "RetroForge finds games by scanning folders you choose. Nothing is ever \
                         sent anywhere \u{2014} identification is local, by hashing the file.",
                    ).weak()));
                    ui.add_space(10.0);
                    if ui.button("Add a ROM folder\u{2026}").clicked() {
                        rescan = self.pick_library_folder(ui.ctx());
                    }
                });
            }
            crate::library::FirstRunState::NoRomsFound { roots } => {
                Self::home_empty(ui, "No ROMs found", |ui| {
                    // Named, not summarised: "0 ROMs found" without the
                    // path is indistinguishable from a scan that never ran.
                    for root in roots {
                        ui.add(readout(
                            egui::RichText::new(format!("0 ROMs found in {}", root.display()))
                                .weak(),
                        ));
                    }
                    ui.add_space(10.0);
                    if ui.button("Add another folder\u{2026}").clicked() {
                        rescan = self.pick_library_folder(ui.ctx());
                    }
                });
            }
            crate::library::FirstRunState::Populated { count } => {
                self.library_toolbar(ui, *count, &mut rescan);
                ui.separator();
                // Ticket W20-20: Continue + shelves on the unfiltered home
                // only — a search or a filter is a request for the list.
                if self.library_search.trim().is_empty()
                    && self.library_console_filter.is_none()
                    && self.library_recency_filter == crate::library::RecencyFilter::All
                {
                    if let Some((path, resume)) = self.library_continue_and_shelves(ui, &library) {
                        resume_request = Some((path, resume));
                    }
                }
                to_play = self.library_grid(ui, &library);
            }
        }

        if !library.issues.is_empty() {
            ui.separator();
            // NFR-010/FM-15: a refused path is named, never silently
            // dropped — a scan that quietly ignores half a library looks
            // identical to one that found nothing.
            ui.collapsing(format!("Skipped ({})", library.issues.len()), |ui| {
                for issue in &library.issues {
                    ui.add(readout(egui::RichText::new(format!("{issue:?}")).weak()));
                }
            });
        }

        if rescan {
            self.rescan_library();
        }
        if let Some(path) = to_play {
            self.launch_rom(&path);
        }
        // Ticket W20-20: the Continue hero's Play / Resume.
        if let Some((path, resume)) = resume_request {
            self.launch_rom(&path);
            if let Some(slot) = resume {
                self.load_from_slot(slot);
            }
        }
    }

    /// Ticket W20-20 (`docs/design/UX_WAVE_20.md` §6): the most recently
    /// played game as a "Continue" hero — Play, and Resume from its newest
    /// save when there is one — then shelves of recently played and
    /// favourite games. Returns the path to launch and, for Resume, the
    /// slot to load.
    pub(super) fn library_continue_and_shelves(
        &mut self,
        ui: &mut egui::Ui,
        library: &crate::library::Library,
    ) -> Option<(std::path::PathBuf, Option<crate::state_slots::SlotId>)> {
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        // (entry, hash, console, last played, favourite) for recognised games.
        let mut known: Vec<(
            &crate::library::LibraryEntry,
            String,
            crate::library::Console,
            Option<u64>,
            bool,
        )> = library
            .entries
            .iter()
            .filter_map(|e| match &e.identity {
                crate::library::EntryIdentity::Recognized {
                    console,
                    normalized_sha256,
                } => {
                    let meta = self
                        .library_meta
                        .get(normalized_sha256)
                        .copied()
                        .unwrap_or_default();
                    Some((
                        e,
                        normalized_sha256.clone(),
                        *console,
                        meta.last_played_epoch_secs,
                        meta.favourite,
                    ))
                }
                crate::library::EntryIdentity::Unrecognized { .. } => None,
            })
            .collect();
        known.sort_by(|a, b| b.3.cmp(&a.3));
        let mut chosen = None;
        let ctx = ui.ctx().clone();

        if let Some((entry, hash, console, Some(last), _)) = known.first().cloned() {
            let newest_save = self.config_root.as_ref().and_then(|root| {
                crate::state_slots::scan(&crate::state_slots::slots_dir(root, &hash))
                    .into_iter()
                    .filter_map(|i| i.saved.map(|s| (i.id, s.timestamp)))
                    .max_by_key(|(_, t)| *t)
                    .map(|(id, _)| id)
            });
            // Ticket W21-05: the Continue hero as the review drew it — a
            // wide banner, the game's picture filling it behind a dark
            // left-to-right shade, the words on the left.
            let width = ui.available_width();
            let (banner, _) =
                ui.allocate_exact_size(egui::vec2(width, 168.0), egui::Sense::hover());
            let radius = egui::CornerRadius::same(crate::theme::OVERLAY_RADIUS);
            ui.painter().rect_filled(
                banner,
                radius,
                crate::theme::console_tint(&tokens, false, &entry.identity),
            );
            if let Some(tex) =
                self.library_thumbnail_texture(&ctx, &hash, &entry.title, Some(console))
            {
                // Cover the right two-thirds, cropped to the banner's shape.
                let art = egui::Rect::from_min_max(
                    egui::pos2(banner.left() + banner.width() * 0.30, banner.top()),
                    banner.right_bottom(),
                );
                let [tw, th] = tex.size();
                #[allow(clippy::cast_precision_loss)]
                let (tw, th) = (tw as f32, th as f32);
                let want = art.width() / art.height();
                let have = tw / th;
                let uv = if have > want {
                    let w = want / have;
                    egui::Rect::from_min_max(
                        egui::pos2((1.0 - w) / 2.0, 0.0),
                        egui::pos2((1.0 + w) / 2.0, 1.0),
                    )
                } else {
                    let h = have / want;
                    egui::Rect::from_min_max(
                        egui::pos2(0.0, (1.0 - h) * 0.6),
                        egui::pos2(1.0, (1.0 - h) * 0.6 + h),
                    )
                };
                ui.painter().image(tex.id(), art, uv, egui::Color32::WHITE);
            }
            // The shade: opaque behind the text, clear over the art.
            let shade = tokens.bg;
            let steps = 24_u8;
            for i in 0..steps {
                let t = f32::from(i) / f32::from(steps);
                let x0 = banner.left() + banner.width() * (0.28 + 0.40 * t);
                let x1 =
                    banner.left() + banner.width() * (0.28 + 0.40 * (t + 1.0 / f32::from(steps)));
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let alpha = (235.0 * (1.0 - t)) as u8;
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(x0, banner.top()),
                        egui::pos2(x1, banner.bottom()),
                    ),
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(shade.r(), shade.g(), shade.b(), alpha),
                );
            }
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    banner.left_top(),
                    egui::pos2(banner.left() + banner.width() * 0.28, banner.bottom()),
                ),
                egui::CornerRadius {
                    nw: radius.nw,
                    sw: radius.sw,
                    ne: 0,
                    se: 0,
                },
                egui::Color32::from_rgba_unmultiplied(shade.r(), shade.g(), shade.b(), 235),
            );
            if let Some(spine) = crate::theme::console_spine(false, &entry.identity) {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(banner.left_top(), egui::vec2(4.0, banner.height())),
                    egui::CornerRadius {
                        nw: radius.nw,
                        sw: radius.sw,
                        ne: 0,
                        se: 0,
                    },
                    spine,
                );
            }
            ui.painter().rect_stroke(
                banner,
                radius,
                egui::Stroke::new(1.0, tokens.line),
                egui::StrokeKind::Inside,
            );
            let mut text_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_max(
                        banner.left_top() + egui::vec2(22.0, 18.0),
                        egui::pos2(
                            banner.left() + banner.width() * 0.55,
                            banner.bottom() - 16.0,
                        ),
                    ))
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            let ui = &mut text_ui;
            ui.label(
                egui::RichText::new("CONTINUE PLAYING")
                    .font(egui::FontId::proportional(11.0))
                    .color(tokens.accent),
            );
            // Accessible name "Continue: <title>" — what a screen reader
            // should say, and distinct from the same game's card below.
            let title = ui.label(
                egui::RichText::new(&entry.title)
                    .font(crate::theme::condensed(26.0))
                    .color(tokens.ink),
            );
            let name = format!("Continue: {}", entry.title);
            title.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
            ui.label(
                egui::RichText::new(format!(
                    "{} \u{b7} last played {}",
                    console.name(),
                    crate::slot_cards::relative_age(last, now, || Self::format_timestamp(last)),
                ))
                .font(egui::FontId::proportional(
                    crate::theme::type_scale::CAPTION,
                ))
                .color(tokens.muted),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                // The primary action is the one that puts the player back
                // where they were: Resume when there is a save, else Play.
                let primary = |text: String| {
                    egui::Button::new(egui::RichText::new(text).strong().color(tokens.bg))
                        .fill(tokens.accent)
                        .min_size(egui::vec2(96.0, 30.0))
                };
                if let Some(slot) = newest_save {
                    let resume = ui
                        .add(primary(format!(
                            "{} Resume ({})",
                            egui_phosphor::regular::PLAY,
                            slot.label()
                        )))
                        .on_hover_text("Start the game and load its newest save");
                    // Spoken without the icon's private-use codepoint.
                    let spoken = format!("Resume ({})", slot.label());
                    resume.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &spoken)
                    });
                    if resume.clicked() {
                        chosen = Some((entry.path.clone(), Some(slot)));
                    }
                    if ui
                        .add(egui::Button::new("Play").min_size(egui::vec2(72.0, 30.0)))
                        .clicked()
                    {
                        chosen = Some((entry.path.clone(), None));
                    }
                } else if ui
                    .add(primary(format!("{} Play", egui_phosphor::regular::PLAY)))
                    .clicked()
                {
                    chosen = Some((entry.path.clone(), None));
                }
            });
            ui.add_space(6.0);
        }

        // Shelves: the next few recently played, then favourites. Clicking
        // a tile selects it (the grid's action bar launches), double-click
        // launches — the grid's own gestures.
        let recent: Vec<_> = known
            .iter()
            .skip(1)
            .filter(|k| k.3.is_some())
            .take(6)
            .cloned()
            .collect();
        let favourites: Vec<_> = known.iter().filter(|k| k.4).take(6).cloned().collect();
        for (title, items) in [("Recently played", recent), ("Favourites", favourites)] {
            if items.is_empty() {
                continue;
            }
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(title)
                    .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                    .color(tokens.ink),
            );
            ui.horizontal(|ui| {
                for (entry, hash, console, _, _) in &items {
                    ui.vertical(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(96.0, 90.0), egui::Sense::hover());
                        match self.library_thumbnail_texture(
                            &ctx,
                            hash,
                            &entry.title,
                            Some(*console),
                        ) {
                            Some(tex) => {
                                ui.put(
                                    rect,
                                    egui::Image::from_texture(&tex).fit_to_exact_size(rect.size()),
                                );
                            }
                            None => {
                                ui.painter().rect_filled(
                                    rect,
                                    tokens.radius_sm,
                                    crate::theme::console_tint(&tokens, false, &entry.identity),
                                );
                            }
                        }
                        let label = ui.add(
                            egui::Label::new(egui::RichText::new(&entry.title).small())
                                .truncate()
                                .sense(egui::Sense::click()),
                        );
                        if label.double_clicked() {
                            chosen = Some((entry.path.clone(), None));
                        } else if label.clicked() {
                            self.library_selected = Some(entry.path.clone());
                        }
                    });
                }
            });
            ui.add_space(4.0);
        }
        if chosen.is_some() || known.first().is_some_and(|k| k.3.is_some()) {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("All games")
                    .font(crate::theme::condensed(crate::theme::type_scale::SUBHEAD))
                    .color(tokens.ink),
            );
        }
        chosen
    }

    /// The shared shape of the two empty states: a title, then the one
    /// thing to do about it, with size carrying the hierarchy.
    ///
    /// One helper rather than two hand-built blocks, because these two
    /// states differ in *what they say*, not in how they look — and the
    /// moment they are built separately they start to drift apart.
    pub(super) fn home_empty(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
        ui.vertical_centered(|ui| {
            // Pushed off dead-centre: optically centred text sits a little
            // above the true middle, and a block starting exactly halfway
            // down reads as low.
            ui.add_space(ui.available_height() * 0.30);
            ui.label(egui::RichText::new(title).heading());
            ui.add_space(6.0);
            ui.scope(|ui| {
                ui.set_max_width(420.0);
                body(ui);
            });
        });
    }

    /// §3.1's search box and console filters. Returns the filtered titles.
    pub(super) fn library_toolbar(&mut self, ui: &mut egui::Ui, count: usize, rescan: &mut bool) {
        // Two rows, matching UX_WAVE_15 §3's wireframe, rather than one —
        // search, the console filter, and the two new recency chips
        // already fill `WINDOW_SIZE`'s width on their own; adding the
        // sort control and the folder/rescan buttons to the SAME
        // `ui.horizontal` overflowed it, and because the folder/rescan
        // block is laid out `right_to_left` independently of the
        // left-to-right cursor, an overflow does not wrap — it OVERLAPS,
        // silently handing every click in the shared region to whichever
        // widget was added later. Splitting the row is what fixes the
        // click, not just the look.
        ui.horizontal(|ui| {
            let search_response = ui.add(
                egui::TextEdit::singleline(&mut self.library_search)
                    .hint_text("Search\u{2026}")
                    .desired_width(180.0),
            );
            // Ticket W15-01: read every frame the toolbar runs, so
            // `library_grid`'s Enter/arrow-key handling always sees this
            // frame's truth rather than a stale one from before the user
            // clicked into (or tabbed out of) the search box.
            self.library_search_focused = search_response.has_focus();
            // `None` is "every console", which is why the filter is an
            // Option rather than a Console with an `All` variant: `All`
            // would be a console that does not exist, and every match on
            // `Console` elsewhere would have to handle it.
            for (label, filter) in [
                ("All", None),
                ("NES", Some(crate::library::Console::Nes)),
                ("SNES", Some(crate::library::Console::Snes)),
            ] {
                ui.selectable_value(&mut self.library_console_filter, filter, label);
            }
            ui.separator();
            // Ticket W15-02, §3: Recently played / Favourites, radio-like
            // with each other. `selectable_value` would need a visible
            // "All" chip to click back to — these two toggle themselves
            // off instead, since "neither" is the ordinary state, not a
            // third chip a player has to remember to press.
            for (label, variant) in [
                (
                    "Recently played",
                    crate::library::RecencyFilter::RecentlyPlayed,
                ),
                ("Favourites", crate::library::RecencyFilter::Favourites),
            ] {
                let active = self.library_recency_filter == variant;
                if ui.selectable_label(active, label).clicked() {
                    self.library_recency_filter = if active {
                        crate::library::RecencyFilter::All
                    } else {
                        variant
                    };
                }
            }
        });

        ui.horizontal(|ui| {
            // Ticket W15-02, §3: "Sort: [Title/Last played/Console]".
            // Three small chips rather than a `ComboBox` — this toolbar
            // already reads as a row of chips, and a fourth control that
            // looked different would stand out for no reason. Clicking
            // the active chip again returns to `None` (the auto default),
            // same toggle-off behaviour as the recency chips above.
            ui.add(readout(egui::RichText::new("Sort:").weak()));
            for (label, variant) in [
                ("Title", crate::library::SortMode::Title),
                ("Last played", crate::library::SortMode::LastPlayed),
                ("Console", crate::library::SortMode::Console),
            ] {
                let active = self.library_sort == Some(variant);
                if ui.selectable_label(active, label).clicked() {
                    self.library_sort = if active { None } else { Some(variant) };
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Add folder\u{2026}").clicked() {
                    *rescan = self.pick_library_folder(ui.ctx());
                }
                if ui.button("Rescan").clicked() {
                    *rescan = true;
                    // Ticket W15-04: only the EXPLICIT Rescan button
                    // arms the "library rescanned" toast —
                    // `poll_library_scan` reads this flag once the
                    // background scan it triggers lands.
                    self.library_rescan_toast_pending = true;
                }
                ui.add(readout(
                    egui::RichText::new(format!("{count} game(s)")).weak(),
                ));
                ui.separator();
                // Ticket W15-05, §3: "[▦][≡]" — the Grid/List toggle,
                // persisted immediately (like every other Settings write
                // in this app) rather than only on the next Settings
                // save, since a view choice made from the toolbar should
                // survive a restart without the user ever opening
                // Settings.
                let mut view_changed = false;
                if crate::icons::icon_toggle(
                    ui,
                    self.library_view == crate::library::LibraryView::List,
                    crate::icons::LIST_VIEW,
                    "List view",
                )
                .clicked()
                {
                    self.library_view = crate::library::LibraryView::List;
                    view_changed = true;
                }
                if crate::icons::icon_toggle(
                    ui,
                    self.library_view == crate::library::LibraryView::Grid,
                    crate::icons::GRID_VIEW,
                    "Grid view",
                )
                .clicked()
                {
                    self.library_view = crate::library::LibraryView::Grid;
                    view_changed = true;
                }
                if view_changed {
                    self.settings.library.view = self.library_view;
                    self.save_settings();
                }
            });
        });
    }

    /// §3.1's library screen, filtered by the toolbar, rendered as either
    /// the row list or the card grid per `self.library_view` (ticket
    /// W15-05's Grid/List toggle) — the two views share every OTHER piece
    /// of state on this page (selection, launch, favourite, context menu),
    /// so a toggle mid-session never loses the user's place. **No box
    /// art fetch** either way — NON_GOALS #5 rules out a network source;
    /// only the three LOCAL sources `crate::thumbnail` implements ever
    /// feed a thumbnail.
    ///
    /// Returns the ROM to open, if one was picked.
    ///
    /// Ticket W15-01 added the selection/launch layer on top of the row
    /// list W10-03 built: a selected-row focus ring, double-click and
    /// Enter both launching, and arrow keys walking the selection. `&mut
    /// self` (this was `&self`) because that state — `library_selected`
    /// — lives on `App`, not on the grid. Ticket W15-05 extended the
    /// arrow-key walk with Left/Right and a column stride for the grid
    /// view (`library_cards`'s own doc on `columns_per_row`).
    pub(super) fn library_grid(
        &mut self,
        ui: &mut egui::Ui,
        library: &crate::library::Library,
    ) -> Option<std::path::PathBuf> {
        // Ticket W15-02: the filter+sort pipeline is now the pure
        // `crate::library::filter_and_sort`, unit-tested on its own in
        // `library.rs` — this call site is just wiring live toolbar state
        // into it.
        let matches: Vec<&crate::library::LibraryEntry> = crate::library::filter_and_sort(
            &library.entries,
            &self.library_meta,
            self.library_console_filter,
            self.library_recency_filter,
            &self.library_search,
            self.library_sort,
        );

        if matches.is_empty() {
            // A fourth state, and it is NOT one of `first_run_state`'s
            // three: the library has games, the filter just excluded them
            // all. Saying "no ROMs found" here would be a lie about the
            // library, and rendering nothing would look like a bug.
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.add(readout(
                    egui::RichText::new("No games match this search.").weak(),
                ));
            });
            return None;
        }

        let mut to_play = None;

        // Ticket W15-01: keyboard (and, via `ui_nav.rs`, gamepad — the
        // pad bridge turns d-pad/Activate into these exact `egui::Key`
        // events, so there is no separate branch for it here) selection
        // over the FILTERED list. Both stand down while the search box
        // has focus, or ArrowDown while typing "beta" would also walk
        // the selection and Enter would launch instead of just accepting
        // the search term.
        let search_has_focus = self.library_search_focused;
        let grid_mode = self.library_view == crate::library::LibraryView::Grid;
        // Ticket W15-05, §11 acceptance 2: "Left/Right move across a row
        // of cards, Up/Down by row" — only meaningful in Grid, so
        // `columns_per_row` is computed even when List is active (cheap)
        // but only consulted when `grid_mode`. `library_cards` lays cards
        // out with the SAME width/spacing constants, so a card's actual
        // per-row count on screen always matches what this arithmetic
        // predicts.
        let columns_per_row = Self::library_grid_columns(ui.available_width());
        let mut moved_by_keyboard = false;
        if !search_has_focus {
            let (down, up, left, right, home, end) = ui.ctx().input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::Home),
                    i.key_pressed(egui::Key::End),
                )
            });
            let horizontal = grid_mode && (left || right);
            if down || up || home || end || horizontal {
                let last = matches.len() - 1;
                let current = self
                    .library_selected
                    .as_ref()
                    .and_then(|p| matches.iter().position(|e| &e.path == p));
                let stride = if grid_mode { columns_per_row } else { 1 };
                let next = if home {
                    0
                } else if end {
                    last
                } else if grid_mode && right {
                    current.map_or(0, |i| (i + 1).min(last))
                } else if grid_mode && left {
                    current.map_or(last, |i| i.saturating_sub(1))
                } else if down {
                    current.map_or(0, |i| (i + stride).min(last))
                } else {
                    // `up`, the only remaining case in this branch.
                    current.map_or(last, |i| i.saturating_sub(stride))
                };
                self.library_selected = Some(matches[next].path.clone());
                moved_by_keyboard = true;

                // Ticket W15-08 acceptance 5: an ArrowUp/Down/Left/Right
                // key ALSO arms egui's own built-in spatial focus
                // navigation (`Memory::Focus::begin_pass` reads the very
                // same key from `RawInput` and records a cardinal
                // `FocusDirection`, independent of anything this
                // function does with it) — and, unless cancelled,
                // `Focus::end_pass` uses it to redirect keyboard focus to
                // whatever OTHER focusable widget sits spatially in that
                // direction from wherever focus was BEFORE this key
                // (typically the star/Play button beside the card this
                // very key just selected). That redirect would run AFTER
                // `library_cards`/`library_rows` calls `request_focus()`
                // on the entry this key selected, silently overriding it
                // and breaking the exact equivalence acceptance 5 asks
                // for. Cancelling the direction here — before either
                // renders — means egui's own spatial search never runs,
                // and `request_focus()` is the only thing left deciding
                // where focus goes.
                ui.ctx()
                    .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
        }

        // Enter launches the current selection — the keyboard/gamepad
        // half of principle 6 (§2): mouse gets double-click, keyboard and
        // pad get Enter/Activate, Play stays as the explicit affordance
        // for anyone who has learned neither gesture.
        if !search_has_focus && ui.ctx().input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(selected) = self.library_selected.clone() {
                if matches.iter().any(|e| e.path == selected) {
                    to_play = Some(selected);
                }
            }
        }

        // Ticket W15-02, §3: Space toggles Favourite on the selected row —
        // stands down while the search box has focus, same reasoning as
        // Enter above (typing "space invaders" must not favourite a game).
        if !search_has_focus && ui.ctx().input(|i| i.key_pressed(egui::Key::Space)) {
            if let Some(selected) = self.library_selected.clone() {
                if let Some(entry) = matches.iter().find(|e| e.path == selected) {
                    if let crate::library::EntryIdentity::Recognized {
                        normalized_sha256, ..
                    } = &entry.identity
                    {
                        self.toggle_favourite(normalized_sha256);
                    }
                }
            }
        }

        // Ticket W15-03: `Start` opens the context menu for the currently
        // selected row — consumed (and cleared) exactly once per press so
        // holding the button does not reopen the menu every frame it stays
        // down. Stands down while the search box has focus, same reasoning
        // as Enter/Space above.
        let pad_menu_requested = !search_has_focus && std::mem::take(&mut self.pad_menu_requested);
        if pad_menu_requested && self.library_selected.is_some() {
            self.library_context_menu_open = true;
        }

        // Ticket W15-07: `tokens.accent` is exactly what the old
        // `Palette::accent` conversion here produced — same colour, now
        // read through the token set every other W15 surface uses.
        // Ticket W15-08: `library_rows` now takes the whole token set
        // (not a bare `accent` `Color32`) so it can pick the pad ring's
        // stroke via `Self::focus_ring_stroke`, same as `library_cards`
        // already does.
        let tokens = crate::theme::Tokens::from_accessibility(&self.settings.accessibility);

        if grid_mode {
            self.library_cards(ui, &matches, &tokens, moved_by_keyboard, &mut to_play);
        } else {
            self.library_rows(ui, &matches, &tokens, moved_by_keyboard, &mut to_play);
        }
        to_play
    }

    /// Ticket W15-08 (`docs/design/UX_WAVE_15.md` §9): the stroke the
    /// library's selection ring draws with — thicker and in a stronger
    /// accent when the pad was the most-recently-active device, exactly
    /// acceptance 2's "the selection ring on the focused card/row is
    /// thicker... and uses a stronger accent". Shared by `library_rows`
    /// and `library_cards` so neither can silently drift from the other's
    /// idea of what the pad ring looks like — the same reasoning
    /// `library_grid_columns` already gives for being one function both
    /// layouts call.
    pub(super) fn focus_ring_stroke(&self, tokens: &crate::theme::Tokens) -> egui::Stroke {
        if self.last_active_input == crate::ui_nav::InputDevice::Gamepad {
            egui::Stroke::new(crate::theme::FOCUS_RING_PAD, tokens.accent_strong)
        } else {
            egui::Stroke::new(crate::theme::FOCUS_RING_MOUSE, tokens.accent)
        }
    }

    /// How many cards fit per row at `available_width` — shared by
    /// `library_cards`'s own layout and `library_grid`'s Left/Right/Up/
    /// Down arithmetic, so the two can never disagree about what "one
    /// row" means. `.max(1)`: a window narrower than one card still
    /// shows a single column rather than dividing by zero.
    #[must_use]
    pub(super) fn library_grid_columns(available_width: f32) -> usize {
        let per_card = CARD_WIDTH + CARD_SPACING;
        ((available_width / per_card).floor() as usize).max(1)
    }

    /// The row list (pre-W15-05 `library_grid`, unchanged in behaviour):
    /// rows, not an `egui::Grid`. A `Grid` sizes every column to its
    /// content, so the whole library huddled into the left third of the
    /// window with two thirds of empty space beside it — a list that
    /// looked like a rendering accident rather than the app's home
    /// screen. A row that lays its title out left-to-right and its Play
    /// button right-to-left fills the width by construction, at any
    /// window size, with no arithmetic to keep in sync.
    pub(super) fn library_rows(
        &mut self,
        ui: &mut egui::Ui,
        matches: &[&crate::library::LibraryEntry],
        tokens: &crate::theme::Tokens,
        moved_by_keyboard: bool,
        to_play: &mut Option<std::path::PathBuf>,
    ) {
        egui::ScrollArea::vertical()
            // `auto_shrink` off horizontally: otherwise the scroll area
            // shrinks to its content and takes the rows back down to the
            // left third, which is the same bug one level up.
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, entry) in matches.iter().enumerate() {
                    // Striping by frame rather than by `Grid::striped`,
                    // since the Grid is gone. Zebra rows earn their keep
                    // at library scale even though three rows do not
                    // need them.
                    let fill = if i % 2 == 1 {
                        ui.visuals().faint_bg_color
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let is_selected =
                        self.library_selected.as_deref() == Some(entry.path.as_path());
                    let mut row_clicked = false;
                    let mut row_double_clicked = false;
                    // Ticket W15-03: hoisted out of the `ui.horizontal`
                    // closure below so the context menu (mouse right-click
                    // AND the pad's Start path) can be attached to it after
                    // the row finishes drawing.
                    let mut title_response: Option<egui::Response> = None;
                    let row = egui::Frame::NONE
                        .fill(fill)
                        .inner_margin(egui::Margin::symmetric(6, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                // The title is the click/double-click
                                // target, via `Label::sense` — NOT a
                                // whole-row `Response::interact` behind
                                // the content. Measured, not guessed: a
                                // row-wide interact added (as `Frame`'s
                                // own response must be) AFTER the Play
                                // button also wins clicks addressed AT
                                // the button, because egui resolves
                                // overlapping widgets by add order for
                                // the whole pass, not by where each
                                // `interact()` call sits in this
                                // function's source. The title and the
                                // button never overlap, so sensing the
                                // title directly can never take a click
                                // the button was supposed to get.
                                let response = ui.add(
                                    egui::Label::new(&entry.title).sense(egui::Sense::click()),
                                );
                                row_double_clicked = response.double_clicked();
                                row_clicked = response.clicked();
                                title_response = Some(response);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Play").clicked() {
                                            *to_play = Some(entry.path.clone());
                                        }
                                        match &entry.identity {
                                            crate::library::EntryIdentity::Recognized {
                                                console,
                                                normalized_sha256,
                                            } => {
                                                // Ticket W15-02, §3: the star
                                                // toggle next to Play. Only
                                                // for a Recognized entry — an
                                                // unrecognized ROM has no
                                                // hash to favourite by.
                                                let favourite = self
                                                    .library_meta
                                                    .get(normalized_sha256)
                                                    .is_some_and(|m| m.favourite);
                                                // W20-05: filled when on, outline when off —
                                                // shape, not colour alone.
                                                let star = if favourite {
                                                    crate::icons::filled(crate::icons::FAVOURITE)
                                                } else {
                                                    egui::RichText::new(crate::icons::FAVOURITE)
                                                };
                                                let label = if favourite {
                                                    "Unfavourite"
                                                } else {
                                                    "Favourite"
                                                };
                                                if crate::icons::icon_button(ui, star, label)
                                                    .clicked()
                                                {
                                                    self.toggle_favourite(normalized_sha256);
                                                }
                                                ui.add(readout(
                                                    egui::RichText::new(console.name()).weak(),
                                                ))
                                                .on_hover_text(format!(
                                                    "sha256 (normalized): {normalized_sha256}"
                                                ));
                                            }
                                            crate::library::EntryIdentity::Unrecognized {
                                                reason,
                                            } => {
                                                // Still playable — §3.1 is
                                                // explicit that an
                                                // unidentified ROM gets a
                                                // generic card, not a
                                                // refusal.
                                                ui.add(readout(
                                                    egui::RichText::new("unrecognized").weak(),
                                                ))
                                                .on_hover_text(reason);
                                            }
                                        }
                                    },
                                );
                            });
                        });

                    if row_double_clicked {
                        // Ticket W15-01 acceptance 1: double-click launches
                        // regardless of what was selected before it.
                        *to_play = Some(entry.path.clone());
                    } else if row_clicked {
                        // Acceptance 2: a single click SELECTS ONLY — it
                        // must not also set `to_play`.
                        self.library_selected = Some(entry.path.clone());
                        // Ticket W15-08 acceptance 5: a mouse-driven
                        // selection change also becomes egui's real
                        // keyboard focus, same as the keyboard/pad path
                        // below — so AccessKit (which reports THAT focus,
                        // not `library_selected`) never disagrees with
                        // what is actually selected, regardless of which
                        // device did the selecting.
                        if let Some(title_response) = &title_response {
                            title_response.request_focus();
                        }
                    }

                    // Ticket W15-03: the context menu. Mouse right-click is
                    // handled by `Response::context_menu` itself (it reads
                    // `secondary_clicked()` internally, so nothing here
                    // needs to test for the button); the pad path is a
                    // second, explicitly-opened `Popup` on the SAME
                    // response, sharing the SAME `library_context_menu_body`
                    // so "the same menu" is a fact about which method
                    // renders the items, not a claim two call sites happen
                    // to agree on today.
                    if let Some(title_response) = &title_response {
                        title_response.context_menu(|ui| {
                            self.library_context_menu_body(ui, entry, &mut *to_play);
                        });
                        if is_selected && self.library_context_menu_open {
                            // `open_bool`'s `&mut bool` must not alias
                            // `self` while `.show`'s closure below also
                            // borrows `self` — a local copy, written back
                            // after, sidesteps that without any unsafe
                            // code.
                            let mut open = true;
                            let popup = egui::Popup::from_response(title_response)
                                .id(title_response.id.with("pad_context_menu"))
                                .open_bool(&mut open);
                            if popup.is_open() {
                                popup.show(|ui| {
                                    self.library_context_menu_body(ui, entry, &mut *to_play);
                                });
                            }
                            self.library_context_menu_open = open;
                        }
                    }

                    if is_selected {
                        // The ring is drawn around the whole row (`row`,
                        // the frame's own response) even though only the
                        // title senses the click — a focus indicator that
                        // only outlined the title text would look like it
                        // was highlighting a search match, not marking
                        // what Enter/Activate will launch.
                        //
                        // WCAG 2.2 non-text contrast (SC 1.4.11): the ring
                        // is `accent` (or, on a pad, `accent_strong`), and
                        // `theme::tests`/`accessibility::tests` already
                        // prove both clear the 3:1 floor against both
                        // `background` and `raised` in every palette.
                        ui.painter().rect_stroke(
                            row.response.rect,
                            2.0,
                            self.focus_ring_stroke(tokens),
                            egui::StrokeKind::Inside,
                        );
                        if moved_by_keyboard {
                            // Scroll only on a keyboard/pad move — a mouse
                            // click already means the row is visible.
                            row.response.scroll_to_me(Some(egui::Align::Center));
                            // Ticket W15-08 acceptance 5: mirror the
                            // keyboard/pad move into egui's own focus, the
                            // same call the mouse-click branch above makes
                            // — so `ctx.memory(|m| m.focused())` equals
                            // this row's id regardless of which device
                            // moved the selection here.
                            if let Some(title_response) = &title_response {
                                title_response.request_focus();
                            }
                        }
                    }
                }
            });
    }

    /// Ticket W15-05, §3: the card grid, an alternative rendering of the
    /// SAME `matches` the row list draws — selection, launch, favourite
    /// and context-menu state all live on `self` and are read/written
    /// identically to `library_rows`, so switching Grid/List mid-session
    /// changes nothing about what is selected or how it behaves.
    ///
    /// `ui.horizontal_wrapped` rather than `egui::Grid`: a `Grid` wants a
    /// fixed column COUNT and this wants a fixed column WIDTH with the
    /// count following from available space (`library_grid_columns`),
    /// which is exactly what a wrapping horizontal layout gives for free.
    pub(super) fn library_cards(
        &mut self,
        ui: &mut egui::Ui,
        matches: &[&crate::library::LibraryEntry],
        tokens: &crate::theme::Tokens,
        moved_by_keyboard: bool,
        to_play: &mut Option<std::path::PathBuf>,
    ) {
        let accent = tokens.accent;
        let high_contrast = self.settings.accessibility.normalized().high_contrast;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(CARD_SPACING, CARD_SPACING);
                ui.horizontal_wrapped(|ui| {
                    for entry in matches {
                        let is_selected =
                            self.library_selected.as_deref() == Some(entry.path.as_path());
                        let mut card_clicked = false;
                        let mut card_double_clicked = false;
                        let mut card_response: Option<egui::Response> = None;

                        let hash = match &entry.identity {
                            crate::library::EntryIdentity::Recognized {
                                normalized_sha256, ..
                            } => Some(normalized_sha256.clone()),
                            crate::library::EntryIdentity::Unrecognized { .. } => None,
                        };

                        // Ticket W21-05: a raised card (soft shadow, inner
                        // highlight) rather than egui's group outline.
                        let card = crate::theme::Elevation::Raised
                            .frame(tokens)
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_width(CARD_WIDTH);
                                ui.vertical(|ui| {
                                    // `Sense::hover()`: the thumbnail box
                                    // is decoration, not the click
                                    // target. The title label below is
                                    // (same as `library_rows`'s title
                                    // `Label`), which is also what gives
                                    // the card an AccessKit/kittest label
                                    // to query by — a bare painted rect
                                    // carries no accessible name at all.
                                    let (thumb_rect, thumb_response) = ui.allocate_exact_size(
                                        egui::vec2(CARD_WIDTH - 12.0, CARD_THUMB_HEIGHT),
                                        egui::Sense::hover(),
                                    );
                                    let ctx = ui.ctx().clone();
                                    let console = match &entry.identity {
                                        crate::library::EntryIdentity::Recognized {
                                            console,
                                            ..
                                        } => Some(*console),
                                        crate::library::EntryIdentity::Unrecognized { .. } => None,
                                    };
                                    let texture = hash.as_ref().and_then(|h| {
                                        self.library_thumbnail_texture(
                                            &ctx,
                                            h,
                                            &entry.title,
                                            console,
                                        )
                                    });
                                    // Ticket W15-09 acceptance 3: a card
                                    // whose current thumbnail came from a
                                    // libretro-thumbnails fetch gets a
                                    // small network-indicator glyph and an
                                    // attribution line on hover — never
                                    // implying "local" when it wasn't
                                    // (`UX_WAVE_15.md` §4).
                                    let is_fetched = hash.as_ref().is_some_and(|h| {
                                        self.library_thumbnail_is_fetched.contains(h)
                                    });
                                    match texture {
                                        Some(tex) => {
                                            // Letterboxed (acceptance 2):
                                            // fit inside `thumb_rect`
                                            // preserving aspect, never
                                            // stretched or cropped, on a
                                            // filled backdrop so a
                                            // narrower-than-box image
                                            // still reads as intentional.
                                            ui.painter().rect_filled(
                                                thumb_rect,
                                                2.0,
                                                ui.visuals().extreme_bg_color,
                                            );
                                            let img_size = tex.size_vec2();
                                            let scale = (thumb_rect.width() / img_size.x)
                                                .min(thumb_rect.height() / img_size.y);
                                            let draw_size = img_size * scale;
                                            let draw_rect = egui::Rect::from_center_size(
                                                thumb_rect.center(),
                                                draw_size,
                                            );
                                            ui.painter().image(
                                                tex.id(),
                                                draw_rect,
                                                egui::Rect::from_min_max(
                                                    egui::pos2(0.0, 0.0),
                                                    egui::pos2(1.0, 1.0),
                                                ),
                                                egui::Color32::WHITE,
                                            );
                                        }
                                        None => {
                                            // Acceptance 4 / W42-07: a
                                            // console-coloured tile with
                                            // the console's name and the
                                            // title wrapped inside it —
                                            // never a picture implying an
                                            // image exists when it does
                                            // not.
                                            crate::theme::paint_placeholder_tile(
                                                ui.painter(),
                                                thumb_rect,
                                                tokens,
                                                high_contrast,
                                                &entry.identity,
                                                &entry.title,
                                            );
                                        }
                                    }
                                    if is_fetched {
                                        // A small glyph in the corner,
                                        // distinct from the console-tint
                                        // placeholder and drawn with theme
                                        // tokens (never a bare literal
                                        // colour) — acceptance 3's network
                                        // indicator.
                                        let dot_center =
                                            thumb_rect.right_top() + egui::vec2(-8.0, 8.0);
                                        ui.painter().circle_filled(
                                            dot_center,
                                            4.0,
                                            tokens.accent_strong,
                                        );
                                        thumb_response.on_hover_text(
                                            "Fetched from the internet — Art: libretro-thumbnails",
                                        );
                                    }
                                    let title_response = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&entry.title).strong(),
                                        )
                                        .sense(egui::Sense::click())
                                        .truncate(),
                                    );
                                    card_clicked = title_response.clicked();
                                    card_double_clicked = title_response.double_clicked();
                                    card_response = Some(title_response);
                                    // Ticket W20-20: what this game's profile lets
                                    // RetroForge do, as chips.
                                    if let Some(chips) =
                                        hash.as_ref().and_then(|h| self.library_badges.chips.get(h))
                                    {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for chip in chips {
                                                egui::Frame::new()
                                                    .fill(tokens.accent_soft)
                                                    .corner_radius(tokens.radius_sm)
                                                    .inner_margin(egui::Margin::symmetric(4, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(*chip)
                                                                .small()
                                                                .color(tokens.ink),
                                                        );
                                                    });
                                            }
                                        });
                                    }

                                    ui.horizontal(|ui| {
                                        match &entry.identity {
                                            crate::library::EntryIdentity::Recognized {
                                                console,
                                                normalized_sha256,
                                            } => {
                                                ui.add(readout(
                                                    egui::RichText::new(console.name())
                                                        .small()
                                                        .weak(),
                                                ));
                                                let favourite = self
                                                    .library_meta
                                                    .get(normalized_sha256)
                                                    .is_some_and(|m| m.favourite);
                                                // W20-05: filled when on, outline when off —
                                                // shape, not colour alone.
                                                let star = if favourite {
                                                    crate::icons::filled(crate::icons::FAVOURITE)
                                                } else {
                                                    egui::RichText::new(crate::icons::FAVOURITE)
                                                };
                                                let label = if favourite {
                                                    "Unfavourite"
                                                } else {
                                                    "Favourite"
                                                };
                                                if crate::icons::icon_button(ui, star, label)
                                                    .clicked()
                                                {
                                                    self.toggle_favourite(normalized_sha256);
                                                }
                                                // §3.1's badges: profile
                                                // matched / has states /
                                                // enhanced settings on.
                                                if self
                                                    .library_badges
                                                    .profile_matched
                                                    .contains(normalized_sha256)
                                                {
                                                    crate::icons::icon_label(
                                                        ui,
                                                        crate::icons::PROFILE,
                                                        "Profile matched",
                                                    );
                                                }
                                                if self
                                                    .library_badges
                                                    .has_states
                                                    .contains(normalized_sha256)
                                                {
                                                    crate::icons::icon_label(
                                                        ui,
                                                        crate::icons::HAS_STATES,
                                                        "Has save states",
                                                    );
                                                }
                                                if self
                                                    .library_badges
                                                    .enhanced
                                                    .contains(normalized_sha256)
                                                {
                                                    crate::icons::icon_label(
                                                        ui,
                                                        crate::icons::ENHANCED_SET,
                                                        "Enhanced settings on",
                                                    );
                                                }
                                            }
                                            crate::library::EntryIdentity::Unrecognized {
                                                reason,
                                            } => {
                                                ui.add(readout(
                                                    egui::RichText::new("unrecognized")
                                                        .small()
                                                        .weak(),
                                                ))
                                                .on_hover_text(reason);
                                            }
                                        }
                                    });
                                });
                            });

                        if card_double_clicked {
                            *to_play = Some(entry.path.clone());
                        } else if card_clicked {
                            self.library_selected = Some(entry.path.clone());
                            // Ticket W15-08 acceptance 5: see the matching
                            // comment in `library_rows` — the click
                            // becomes egui's real focus too, so AccessKit
                            // never disagrees with `library_selected`.
                            if let Some(card_response) = &card_response {
                                card_response.request_focus();
                            }
                        }

                        if let Some(card_response) = &card_response {
                            card_response.context_menu(|ui| {
                                self.library_context_menu_body(ui, entry, &mut *to_play);
                            });
                            if is_selected && self.library_context_menu_open {
                                let mut open = true;
                                let popup = egui::Popup::from_response(card_response)
                                    .id(card_response.id.with("pad_context_menu"))
                                    .open_bool(&mut open);
                                if popup.is_open() {
                                    popup.show(|ui| {
                                        self.library_context_menu_body(ui, entry, &mut *to_play);
                                    });
                                }
                                self.library_context_menu_open = open;
                            }
                        }

                        // Ticket W15-07 acceptance 4: hover elevation on
                        // library cards, the grid's version of the Run
                        // button's `animate_bool_responsive` hover — the
                        // ONLY other place this crate hand-animates
                        // anything. Keyed on the entry's own path (not a
                        // shared id) so hovering one card does not also
                        // animate every other card sharing the id. The
                        // card's `Frame::show` allocates the rect with
                        // hover sense already (`egui::Ui::allocate_rect`'s
                        // default), so `ui.interact` here reads that same
                        // interaction rather than creating a second,
                        // competing sense.
                        let hover_id = egui::Id::new("rf_card_hover").with(&entry.path);
                        // Ticket W20-20: the console's colour as a spine down the card's
                        // left edge — identity at a glance, not only in the small label.
                        if let Some(spine) =
                            crate::theme::console_spine(high_contrast, &entry.identity)
                        {
                            let r = card.response.rect;
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    r.left_top(),
                                    egui::vec2(4.0, r.height()),
                                ),
                                egui::CornerRadius {
                                    nw: 4,
                                    sw: 4,
                                    ne: 0,
                                    se: 0,
                                },
                                spine,
                            );
                        }
                        let hovered = ui
                            .interact(card.response.rect, hover_id, egui::Sense::hover())
                            .hovered();
                        let warmth = ui.ctx().animate_bool_responsive(hover_id, hovered);
                        if warmth > 0.0 {
                            ui.painter().rect_stroke(
                                card.response.rect,
                                tokens.radius_md,
                                egui::Stroke::new(
                                    1.0 + warmth,
                                    crate::theme::mix(tokens.line, accent, 0.6 * warmth),
                                ),
                                egui::StrokeKind::Outside,
                            );
                        }

                        if is_selected {
                            ui.painter().rect_stroke(
                                card.response.rect,
                                tokens.radius_sm,
                                self.focus_ring_stroke(tokens),
                                egui::StrokeKind::Inside,
                            );
                            if moved_by_keyboard {
                                card.response.scroll_to_me(Some(egui::Align::Center));
                                // Ticket W15-08 acceptance 5: mirror a
                                // keyboard/pad selection move into egui's
                                // real focus — same reasoning as
                                // `library_rows`'s matching branch.
                                if let Some(card_response) = &card_response {
                                    card_response.request_focus();
                                }
                            }
                        }
                    }
                });
            });
    }

    /// Ticket W15-03 (`UX_WAVE_15.md` §3): the per-row context menu's
    /// contents, shared verbatim by the mouse (`Response::context_menu`,
    /// right-click) and pad (`Start` on the focused row) call sites in
    /// `library_grid`.
    pub(super) fn library_context_menu_body(
        &mut self,
        ui: &mut egui::Ui,
        entry: &crate::library::LibraryEntry,
        to_play: &mut Option<std::path::PathBuf>,
    ) {
        if ui.button("Play").clicked() {
            *to_play = Some(entry.path.clone());
            ui.close();
        }
        ui.menu_button("Play in mode", |ui| {
            for option in crate::game_settings::Mode::all() {
                if ui.button(option.display_name()).clicked() {
                    // Only a Recognized entry has a hash to persist the
                    // mode against — an unrecognized ROM still launches,
                    // it just cannot remember which mode it launched in.
                    if let crate::library::EntryIdentity::Recognized {
                        normalized_sha256, ..
                    } = &entry.identity
                    {
                        if let Some(root) = self.config_root.clone() {
                            let mut settings = crate::game_settings::load(&root, normalized_sha256);
                            settings.mode = option;
                            match crate::game_settings::save(&root, normalized_sha256, &settings) {
                                Ok(_) => {
                                    self.library_meta.insert(
                                        normalized_sha256.clone(),
                                        crate::library::RecencyMeta {
                                            last_played_epoch_secs: settings.last_played_epoch_secs,
                                            play_count: settings.play_count,
                                            favourite: settings.favourite,
                                        },
                                    );
                                }
                                Err(e) => {
                                    self.status = format!("Could not save game settings: {e}");
                                }
                            }
                        }
                    }
                    *to_play = Some(entry.path.clone());
                    ui.close();
                }
            }
        });
        match &entry.identity {
            crate::library::EntryIdentity::Recognized {
                normalized_sha256, ..
            } => {
                let favourite = self
                    .library_meta
                    .get(normalized_sha256)
                    .is_some_and(|m| m.favourite);
                if ui
                    .button(if favourite {
                        "Unfavourite"
                    } else {
                        "Favourite"
                    })
                    .clicked()
                {
                    self.toggle_favourite(normalized_sha256);
                    ui.close();
                }
                if ui.button("Game settings").clicked() {
                    let settings = self
                        .config_root
                        .clone()
                        .map(|root| crate::game_settings::load(&root, normalized_sha256))
                        .unwrap_or_default();
                    self.game_settings_target = Some(GameSettingsTarget {
                        hash: normalized_sha256.clone(),
                        title: entry.title.clone(),
                        settings,
                    });
                    self.show_game_settings = true;
                    ui.close();
                }
            }
            crate::library::EntryIdentity::Unrecognized { .. } => {
                // Neither control has a hash to key by — disabled rather
                // than absent, so the menu shape stays the same for every
                // row and the reason is a tooltip away.
                ui.add_enabled(false, egui::Button::new("Favourite"))
                    .on_disabled_hover_text("Unrecognized ROM: no hash to key a favourite by");
                ui.add_enabled(false, egui::Button::new("Game settings"))
                    .on_disabled_hover_text("Unrecognized ROM: no hash to key settings by");
            }
        }
        if ui.button(Self::reveal_menu_label()).clicked() {
            crate::reveal::reveal_in_file_manager(&entry.path);
            ui.close();
        }
        if ui.button("Hash info").clicked() {
            self.open_hash_info(entry);
            ui.close();
        }
    }

    /// Platform-appropriate label for the "reveal in file manager" item
    /// (`UX_WAVE_15.md` §3's "Show in Finder/Explorer").
    pub(super) const fn reveal_menu_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "Show in Finder"
        } else if cfg!(target_os = "windows") {
            "Show in Explorer"
        } else {
            "Show in file manager"
        }
    }

    /// Ticket W15-03: compute the "Hash info" popup content for one library
    /// entry. Re-reads and re-hashes the file rather than trusting
    /// `entry.identity`'s single normalized sha256 — the popup's whole
    /// point is to show the FULL family (crc32/md5/sha1/sha256) `rf-cart`
    /// computes, which `LibraryEntry` does not carry (`library.rs`'s
    /// `EntryIdentity::Recognized` keeps only the one hash profiles key on).
    pub(super) fn open_hash_info(&mut self, entry: &crate::library::LibraryEntry) {
        let bytes = match rom_open::load_rom_bytes(&entry.path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.hash_info = Some(HashInfoPopup {
                    title: entry.title.clone(),
                    hashes: None,
                    profile: None,
                    error: Some(format!("Could not read ROM: {e}")),
                });
                return;
            }
        };
        let (hashes, profile) = match rf_cart::Cartridge::load(&bytes) {
            Ok(
                rf_cart::Cartridge::Nes { identity, .. }
                | rf_cart::Cartridge::Snes { identity, .. },
            ) => {
                let profile = self
                    .find_profile(&identity.normalized)
                    .map(|(_, path)| path);
                (Some(identity.normalized), profile)
            }
            Err(_) => (None, None),
        };
        self.hash_info = Some(HashInfoPopup {
            title: entry.title.clone(),
            hashes,
            profile,
            error: None,
        });
    }

    /// The "Hash info" popup window (ticket W15-03).
    pub(super) fn hash_info_window(&mut self, ctx: &egui::Context) {
        let Some(info) = &self.hash_info else {
            return;
        };
        let mut open = true;
        egui::Window::new(format!("Hash info \u{2014} {}", info.title))
            .id(egui::Id::new("hash_info_window"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                if let Some(e) = &info.error {
                    ui.label(e);
                } else if let Some(h) = &info.hashes {
                    ui.monospace(format!("sha256: {}", h.sha256));
                    ui.monospace(format!("sha1:   {}", h.sha1));
                    ui.monospace(format!("md5:    {}", h.md5));
                    ui.monospace(format!("crc32:  {}", h.crc32));
                    ui.separator();
                    match &info.profile {
                        Some(p) => {
                            ui.label(format!("Profile match: {}", p.display()));
                        }
                        None => {
                            ui.label("Profile match: none");
                        }
                    }
                } else {
                    ui.label(
                        "Not a recognized cartridge \u{2014} no normalized hash family available.",
                    );
                }
            });
        if !open {
            self.hash_info = None;
        }
    }

    /// Open a folder picker and add what it returns to the roots.
    /// `true` if a rescan is now owed.
    pub(super) fn pick_library_folder(&mut self, ctx: &egui::Context) -> bool {
        let Some(folder) = rfd::FileDialog::new().pick_folder() else {
            return false;
        };
        // Ticket W21-11: a folder already listed is not added twice.
        if self.library_roots.iter().any(|root| root.path() == folder) {
            self.toasts.push(
                crate::toast::ToastKind::Info,
                "That folder is already in your library",
                ctx,
            );
            return false;
        }
        self.library_roots
            .push(crate::library::LibraryRoot::Bare(folder));
        self.save_library_roots();
        // Ticket W15-04: "ROM folder added" toast. The rescan this
        // triggers (the caller sets `rescan = true` and `library_home`
        // calls `self.rescan_library()`) gets its OWN toast only when the
        // user pressed Rescan directly — see
        // `library_rescan_toast_pending`'s doc comment for why adding a
        // folder does not also fire "library rescanned".
        self.toasts
            .push(crate::toast::ToastKind::Info, "ROM folder added", ctx);
        true
    }

    /// Flip the favourite star for one game, by hash (ticket W15-02, §3).
    /// Loads that game's OWN settings file rather than trusting
    /// `library_meta`'s cache for the write — the cache is a read-side
    /// convenience (`library_meta`'s own doc), and starting the flip from
    /// a stale in-memory copy risks clobbering a field this session never
    /// loaded. Updates the cache afterwards so the star repaints this
    /// frame without a rescan.
    pub(super) fn toggle_favourite(&mut self, normalized_sha256: &str) {
        let Some(root) = self.config_root.clone() else {
            return;
        };
        let mut settings = crate::game_settings::load(&root, normalized_sha256);
        settings.favourite = !settings.favourite;
        if let Err(e) = crate::game_settings::save(&root, normalized_sha256, &settings) {
            self.status = format!("Could not save game settings: {e}");
            return;
        }
        self.library_meta.insert(
            normalized_sha256.to_string(),
            crate::library::RecencyMeta {
                last_played_epoch_secs: settings.last_played_epoch_secs,
                play_count: settings.play_count,
                favourite: settings.favourite,
            },
        );
    }

    /// Ticket W21-04: load the video settings in force for the open game.
    pub(super) fn resolve_video(&mut self) {
        let (video, scope) = self
            .settings
            .resolve_video(Some(self.console_label), self.current_game_hash.as_deref());
        self.video = video;
        self.video_scope = scope;
    }

    /// Rescan the configured roots, on a worker thread (ticket W14-02).
    ///
    /// Returns immediately. [`Self::poll_library_scan`] picks the result
    /// up; until then the previous library keeps showing, because a grid
    /// that empties itself while refreshing reads as "your games are
    /// gone".
    ///
    /// A scan already in flight is left alone rather than joined by a
    /// second one: `library_home` asks for a scan whenever it has no
    /// library, which is every frame until one arrives, and spawning a
    /// thread per frame over a 6 GB collection is its own outage.
    pub(super) fn rescan_library(&mut self) {
        if self.library_scan.is_some() {
            return;
        }
        self.library_scans += 1;
        let roots = self.library_roots.clone();
        let config_root = crate::bindings_store::config_root();
        let (tx, rx) = std::sync::mpsc::channel();
        // Detached deliberately: nothing waits for this thread, and if the
        // receiver is gone because the app closed, `send` fails and the
        // thread ends. A scan holds no lock and owns its inputs.
        std::thread::Builder::new()
            .name("library-scan".to_string())
            .spawn(move || {
                let library = Self::scan_with_cache(&roots, config_root.as_deref());
                let _ = tx.send(library);
            })
            .map_or_else(
                |_| {
                    // A machine that cannot spawn a thread still deserves a
                    // library; do it here rather than show nothing for ever.
                    let config_root = crate::bindings_store::config_root();
                    let library =
                        Self::scan_with_cache(&self.library_roots, config_root.as_deref());
                    self.library_meta = Self::load_library_meta(&library, config_root.as_deref());
                    self.library_badges = Self::load_badges(&library, config_root.as_deref());
                    self.library = Some(library);
                },
                |_handle| {
                    self.library_scan = Some(rx);
                },
            );
    }

    /// Ticket W15-02: this scan's play history, keyed by normalized hash —
    /// read once here rather than once per row per frame in `library_grid`
    /// (UX_WAVE_15 §11 acceptance 1). Two entries that share a hash (a
    /// bare file beside its `.zip`, `library::scan`'s own doc on why those
    /// are not deduped) read the same settings file, so the map is keyed
    /// by hash rather than by entry.
    pub(super) fn load_library_meta(
        library: &crate::library::Library,
        config_root: Option<&std::path::Path>,
    ) -> std::collections::BTreeMap<String, crate::library::RecencyMeta> {
        let Some(root) = config_root else {
            return std::collections::BTreeMap::new();
        };
        let mut meta = std::collections::BTreeMap::new();
        for entry in &library.entries {
            if let crate::library::EntryIdentity::Recognized {
                normalized_sha256, ..
            } = &entry.identity
            {
                if meta.contains_key(normalized_sha256) {
                    continue;
                }
                let settings = crate::game_settings::load(root, normalized_sha256);
                meta.insert(
                    normalized_sha256.clone(),
                    crate::library::RecencyMeta {
                        last_played_epoch_secs: settings.last_played_epoch_secs,
                        play_count: settings.play_count,
                        favourite: settings.favourite,
                    },
                );
            }
        }
        meta
    }

    /// Ticket W15-05: the card grid's extra badges (`LibraryBadges`),
    /// computed once per scan for the same "cheap enough per row" reason
    /// [`Self::load_library_meta`] is. Profile matching is looked up ONCE
    /// (`crate::level_view::all_profile_sha256s` walks the profiles
    /// directory) and then checked per-hash in memory, rather than
    /// re-walking the directory per entry.
    pub(super) fn load_badges(
        library: &crate::library::Library,
        config_root: Option<&std::path::Path>,
    ) -> LibraryBadges {
        // W24-02: the player's own profiles count too (theirs first).
        let roots: Vec<std::path::PathBuf> = config_root
            .map(crate::profile_builder::user_profiles_root)
            .into_iter()
            .chain(std::iter::once(Self::profiles_root()))
            .collect();
        let mut profile_sha256s = std::collections::HashSet::new();
        let mut chips = std::collections::HashMap::new();
        for root in roots.iter().rev() {
            profile_sha256s.extend(crate::level_view::all_profile_sha256s(root));
            chips.extend(crate::level_view::profile_chips_by_sha256(root));
        }
        let mut badges = LibraryBadges {
            chips,
            ..LibraryBadges::default()
        };
        let Some(root) = config_root else {
            return badges;
        };
        for entry in &library.entries {
            if let crate::library::EntryIdentity::Recognized {
                normalized_sha256, ..
            } = &entry.identity
            {
                if profile_sha256s.contains(normalized_sha256) {
                    badges.profile_matched.insert(normalized_sha256.clone());
                }
                if badges.has_states.contains(normalized_sha256)
                    && badges.enhanced.contains(normalized_sha256)
                {
                    continue; // already known both ways for this hash
                }
                let states_dir = crate::state_slots::slots_dir(root, normalized_sha256);
                if crate::state_slots::scan(&states_dir)
                    .iter()
                    .any(|s| s.saved.is_some())
                {
                    badges.has_states.insert(normalized_sha256.clone());
                }
                let settings = crate::game_settings::load(root, normalized_sha256);
                if settings.mode.enhancement_active() {
                    badges.enhanced.insert(normalized_sha256.clone());
                }
            }
        }
        badges
    }

    /// Ticket W15-05 acceptance 1: capture the first rendered frame once
    /// per ROM hash, on the first frame the CURRENTLY RUNNING game
    /// produces that is not a flat colour (`crate::thumbnail::
    /// frame_is_non_uniform` — never frame 0's black). A no-op with no
    /// loaded ROM, no thumbnail cache, or a hash already captured.
    pub(super) fn maybe_capture_first_frame(&mut self, rgba: &[u8], width: usize, height: usize) {
        let Some(hash) = self.current_game_hash.clone() else {
            return;
        };
        let Some(cache) = self.thumbnail_cache.as_mut() else {
            return;
        };
        if crate::thumbnail::has_first_frame(cache, &hash) {
            return;
        }
        if !crate::thumbnail::frame_is_non_uniform(rgba) {
            return;
        }
        let Ok(w) = u32::try_from(width) else { return };
        let Ok(h) = u32::try_from(height) else { return };
        let png = rf_renderer::png::encode_rgba(rgba, w, h);
        if crate::thumbnail::put_first_frame(cache, &hash, &png).is_ok() {
            // The grid may already have cached "no thumbnail" for this
            // hash from before this capture landed — drop it so the next
            // frame the grid draws re-resolves and picks the new capture
            // up (§4's priority order still runs; a save-state screenshot
            // taken since would still win, correctly).
            self.library_thumbnail_textures.remove(&hash);
        }
    }

    /// Ticket W21-10: store `rgba` as this game's library picture,
    /// replacing the boot-frame capture (the same cache entry, so the
    /// library's source order is unchanged: a save screenshot still wins).
    /// Returns whether it was stored. A flat frame (a fade, a black
    /// screen) is never stored.
    pub(super) fn capture_gameplay_thumbnail(
        &mut self,
        rgba: &[u8],
        width: usize,
        height: usize,
    ) -> bool {
        let Some(hash) = self.current_game_hash.clone() else {
            return false;
        };
        let Some(cache) = self.thumbnail_cache.as_mut() else {
            return false;
        };
        if !crate::thumbnail::frame_is_non_uniform(rgba) {
            return false;
        }
        let (Ok(w), Ok(h)) = (u32::try_from(width), u32::try_from(height)) else {
            return false;
        };
        let png = rf_renderer::png::encode_rgba(rgba, w, h);
        let stored = crate::thumbnail::put_first_frame(cache, &hash, &png).is_ok();
        if stored {
            self.library_thumbnail_textures.remove(&hash);
        }
        stored
    }

    /// Ticket W15-05, §4: the most recent OCCUPIED save-state slot's
    /// screenshot bytes for `rom_sha256`, or `None` if there is no config
    /// root, no slots directory, or no slot carries a thumbnail yet.
    pub(super) fn latest_save_state_screenshot_bytes(&self, rom_sha256: &str) -> Option<Vec<u8>> {
        let root = self.config_root.as_ref()?;
        let dir = crate::state_slots::slots_dir(root, rom_sha256);
        let best = crate::state_slots::scan(&dir)
            .into_iter()
            .filter_map(|slot| slot.saved)
            .filter(|saved| saved.thumbnail.is_some())
            .max_by_key(|saved| saved.timestamp)?;
        std::fs::read(best.thumbnail.expect("filtered on is_some above")).ok()
    }

    /// Ticket W15-05/W15-09, §4: resolve the winning thumbnail source's
    /// PNG bytes for one library entry, per
    /// `crate::thumbnail::thumbnail_source_with_fetch`'s priority order
    /// (save-state screenshot, first-frame, user art folder, then
    /// fetched art). Returns the bytes plus whether they came from a
    /// fetch — the second half is what lets the caller draw the network
    /// indicator (acceptance 3). `(None, false)` means no thumbnail from
    /// any of the four sources — the caller draws the placeholder card.
    ///
    /// As a side effect, when nothing local exists and the "Fetch box art
    /// from the internet" toggle is on, this queues a background fetch
    /// (`Self::request_art_fetch`) for next frame to pick up — never
    /// blocking THIS frame on network I/O.
    pub(super) fn resolve_thumbnail_png(
        &mut self,
        rom_sha256: &str,
        title: &str,
        console: Option<crate::library::Console>,
    ) -> (Option<Vec<u8>>, bool) {
        let save_state_png = self.latest_save_state_screenshot_bytes(rom_sha256);
        let first_frame_png = self.thumbnail_cache.as_mut().and_then(|cache| {
            crate::thumbnail::get_first_frame(cache, rom_sha256)
                .ok()
                .flatten()
        });
        let user_art_png = self
            .settings
            .paths
            .art_folder
            .as_ref()
            .and_then(|folder| crate::thumbnail::find_user_art(folder, title))
            .and_then(|path| std::fs::read(path).ok());
        let fetched_png = self.art_cache.as_mut().and_then(|cache| {
            crate::art::get_fetched_art(cache, rom_sha256)
                .ok()
                .flatten()
        });

        let has_local =
            save_state_png.is_some() || first_frame_png.is_some() || user_art_png.is_some();
        if fetched_png.is_none()
            && crate::art::should_fetch(self.settings.paths.fetch_art, has_local)
        {
            if let Some(console) = console {
                self.request_art_fetch(rom_sha256, title, console);
            }
        }

        match crate::thumbnail::thumbnail_source_with_fetch(
            save_state_png.is_some(),
            first_frame_png.is_some(),
            user_art_png.is_some(),
            fetched_png.is_some(),
        ) {
            Some(crate::thumbnail::ThumbnailSource::SaveState) => (save_state_png, false),
            Some(crate::thumbnail::ThumbnailSource::FirstFrame) => (first_frame_png, false),
            Some(crate::thumbnail::ThumbnailSource::UserArt) => (user_art_png, false),
            Some(crate::thumbnail::ThumbnailSource::Fetched) => (fetched_png, true),
            None => (None, false),
        }
    }

    /// Ticket W15-09: queue a background fetch for `rom_sha256`, spawning
    /// the fetch worker on first use (module doc on the `art_fetcher`
    /// field). A no-op with no config root — a fetched image with
    /// nowhere to cache it would just be re-fetched every frame it is on
    /// screen, and this is strictly a "nice to have" enhancement over the
    /// three local sources, never worth that.
    pub(super) fn request_art_fetch(
        &mut self,
        rom_sha256: &str,
        title: &str,
        console: crate::library::Console,
    ) {
        if self.config_root.is_none() {
            return;
        }
        if self.art_fetcher.is_none() {
            // Same waker pattern as `spawn_with_waker`'s call site (ticket
            // W14-20 defect 2): wake the UI thread directly when a result
            // lands, rather than relying solely on the ordinary redraw
            // cadence, since the library screen can sit idle for a while
            // between input events.
            let ctx_for_waker = self.ctx.clone();
            let waker: Arc<dyn Fn() + Send + Sync> =
                Arc::new(move || ctx_for_waker.request_repaint());
            self.art_fetcher = Some(crate::art::ArtFetcher::spawn(
                Arc::clone(&self.art_client),
                Some(waker),
            ));
        }
        let url = crate::art::thumbnail_url(crate::art::system_name(console), title);
        if let Some(fetcher) = self.art_fetcher.as_mut() {
            fetcher.request(rom_sha256, &url);
        }
    }

    /// Ticket W15-09: adopt whatever fetch results have arrived since the
    /// last poll — cache successes, drop the stale "no thumbnail" texture
    /// entry so the grid re-resolves and picks the new art up, and toast
    /// at most once per session on any failure (acceptance 4).
    pub(super) fn poll_art_fetch(&mut self, ctx: &egui::Context) {
        let Some(fetcher) = self.art_fetcher.as_mut() else {
            return;
        };
        let results = fetcher.poll();
        if results.is_empty() {
            return;
        }
        let mut any_failure = false;
        for result in results {
            match result.outcome {
                Ok(bytes) => {
                    if let Some(cache) = self.art_cache.as_mut() {
                        let _ = crate::art::put_fetched_art(cache, &result.rom_sha256, &bytes);
                    }
                    self.library_thumbnail_textures.remove(&result.rom_sha256);
                }
                Err(_) => any_failure = true,
            }
        }
        if any_failure && !self.art_fetch_failure_toast_shown {
            self.art_fetch_failure_toast_shown = true;
            self.toasts.push(
                crate::toast::ToastKind::Error,
                "Box art fetch failed, will retry next launch",
                ctx,
            );
        }
    }

    /// Ticket W15-05: the card grid's thumbnail texture for one hash,
    /// resolved and decoded at most once per session per hash
    /// (`library_thumbnail_textures`'s own doc explains why `None` is
    /// cached too). Decoding lives HERE rather than in `crate::thumbnail`
    /// because this is the one place that already owns an `egui::Context`
    /// to load a texture into (module doc on `crate::thumbnail`).
    pub(super) fn library_thumbnail_texture(
        &mut self,
        ctx: &egui::Context,
        rom_sha256: &str,
        title: &str,
        console: Option<crate::library::Console>,
    ) -> Option<egui::TextureHandle> {
        if let Some(cached) = self.library_thumbnail_textures.get(rom_sha256) {
            return cached.clone();
        }
        let (png, is_fetched) = self.resolve_thumbnail_png(rom_sha256, title, console);
        let texture = png.and_then(|png| {
            let decoded = image::load_from_memory(&png).ok()?.to_rgba8();
            let (w, h) = (decoded.width() as usize, decoded.height() as usize);
            if w == 0 || h == 0 {
                return None;
            }
            let color = egui::ColorImage::from_rgba_unmultiplied([w, h], decoded.as_raw());
            Some(ctx.load_texture(
                format!("library-thumb-{rom_sha256}"),
                color,
                egui::TextureOptions::LINEAR,
            ))
        });
        if texture.is_some() && is_fetched {
            self.library_thumbnail_is_fetched
                .insert(rom_sha256.to_string());
        } else {
            self.library_thumbnail_is_fetched.remove(rom_sha256);
        }
        self.library_thumbnail_textures
            .insert(rom_sha256.to_string(), texture.clone());
        texture
    }

    /// Scan, reusing the on-disk cache and writing back anything new
    /// (ticket W14-02). Pure: no `&self`, so it can run on a worker.
    pub(super) fn scan_with_cache(
        roots: &[crate::library::LibraryRoot],
        config_root: Option<&std::path::Path>,
    ) -> crate::library::Library {
        let mut cache = config_root
            .map(crate::library_cache::LibraryCache::load)
            .unwrap_or_default();
        let (library, learned) = crate::library::scan_cached(roots, &mut cache);
        // Only rewrite when something was actually read, so an unchanged
        // library does not rewrite a multi-thousand-entry file on every
        // launch. Failing to save is cosmetic: it costs the next scan its
        // speed, never its correctness.
        if learned {
            if let Some(root) = config_root {
                let _ = cache.save(root);
            }
        }
        library
    }

    /// Adopt a finished background scan, if one has finished.
    pub(super) fn poll_library_scan(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.library_scan.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(library) => {
                // Ticket W15-04: "library rescanned (with count)" —
                // only for a scan the Rescan button asked for; the
                // initial automatic scan on boot (`library_home`) never
                // sets this flag, so it stays silent as it always was.
                if self.library_rescan_toast_pending {
                    self.library_rescan_toast_pending = false;
                    self.toasts.push(
                        crate::toast::ToastKind::Info,
                        format!("Library rescanned ({} game(s))", library.entries.len()),
                        ctx,
                    );
                }
                self.library_meta = Self::load_library_meta(
                    &library,
                    crate::bindings_store::config_root().as_deref(),
                );
                self.library_badges =
                    Self::load_badges(&library, crate::bindings_store::config_root().as_deref());
                self.library = Some(library);
                self.library_scan = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            // The worker died without sending. Drop the receiver so a
            // later rescan can start; leaving it would wedge the library
            // for the rest of the session.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.library_scan = None;
            }
        }
    }

    /// Whether a scan is running right now (ticket W14-02).
    #[must_use]
    pub(super) fn library_scan_in_flight(&self) -> bool {
        self.library_scan.is_some()
    }

    /// A `FrameMsg` with only the fields the diorama paths read filled in.
    pub(super) fn synthetic_frame_msg(
        rgba: Vec<u8>,
        sprite_rgba: Vec<u8>,
        width: usize,
        height: usize,
        snes: core_thread::SnesDebugFrame,
        mode7: Option<Box<rf_core_api::Mode7Frame>>,
    ) -> core_thread::FrameMsg {
        core_thread::FrameMsg {
            governors: crate::clock_governor::GovernorReport::default(),
            loading: None,
            paced: true,
            rewind: None,
            level_probe: None,
            script_window: None,
            audio_fill: None,
            hd: None,
            hd_mode7: None,
            hires: None,
            mode7_shown: false,
            gsu_poly_jobs: Vec::new(),
            rgba,
            line_palettes: Vec::new(),
            width,
            height,
            frame_count: 0,
            last_scanline: None,
            bg_rgba: Vec::new(),
            sprite_rgba,
            margin_sprites: Vec::new(),
            hud_dots: Vec::new(),
            presentation: None,
            scene: None,
            margin_draw: None,
            interp: None,
            copies_refused_by_hooks: false,
            oam: Box::new([0u8; 256]),
            audio_traces: Vec::new(),
            coverage: None,
            rebuild: None,
            naming: None,
            hooks: None,
            snes: Some(Box::new(snes)),
            vram: Box::new([0u8; 0x1000]),
            cpu_regs: Box::new(rf_core_api::CpuRegs::None),
            palette_ram: Box::new([0u8; 32]),
            wram: Box::new([0u8; 0x0800]),
            camera_search: None,
            items: Vec::new(),
            prg_ram: Box::new([0u8; 0x2000]),
            sprite_height_px: 8,
            mode7,
            layer_frames: None,
            backdrop_rows: Vec::new(),
            layer_order: Vec::new(),
            line_regs: Vec::new(),
            sub_fill: Vec::new(),
            tile_grids: Vec::new(),
            sprites: Vec::new(),
            heights: None,
        }
    }

    /// The memory panel's state (ticket W13-02d) — the same door the UI
    /// uses, for the end-to-end test that proves an edit reaches the
    /// machine.
    #[doc(hidden)]
    pub fn debug_memory_mut(&mut self) -> &mut crate::debug_dock::MemoryPanelData {
        &mut self.debug_panels.data.memory
    }

    /// Persist the configured roots, reporting failure into the status line
    /// rather than swallowing it.
    pub(super) fn save_library_roots(&mut self) {
        let Some(root) = self.config_root.clone() else {
            self.status =
                "No config directory; library folders apply to this session only.".to_string();
            return;
        };
        if let Err(e) = crate::library_roots::save(&root, &self.library_roots) {
            self.status = format!("Could not save library folders: {e}");
        }
    }
}
