use super::*;

/// A `FrameMsg` with every field at its cheapest legal value — enough
/// to exercise [`publish_frame`]'s bookkeeping without needing a real
/// stepped frame's actual pixels, which `publish_frame` never looks
/// at.
/// A widened (widescreen) line reaches the accuracy-exact bundle as the
/// console's own middle 256 dots, not the first 256 (which are margin):
/// the shift that made stitched canvases repeat terrain (2026-10-16).
#[test]
fn a_widened_line_gives_the_bundle_its_middle() {
    use rf_core_api::CoreSink as _;
    let mut frame = rf_renderer::FrameBuffer::new();
    let mut bundle = rf_core_api::FrameBundleBuilder::new(256, 1);
    let pad = 128usize;
    let line: Vec<rf_core_api::PpuPixel> = (0..256 + 2 * pad)
        .map(|x| rf_core_api::PpuPixel {
            palette_index: (x % 251) as u8,
            layer: rf_core_api::PixelLayer::Background(0),
            sprite_id: None,
            priority: 0,
        })
        .collect();
    FanoutSink {
        frame: &mut frame,
        layers: None,
        bundle: &mut bundle,
        audio: None,
        overlay: None,
    }
    .video_scanline_widened(0, &line, pad);
    let video = bundle.take(0).video;
    assert_eq!(video[0].palette_index, (pad % 251) as u8);
    assert_eq!(video[255].palette_index, ((pad + 255) % 251) as u8);
}

/// A distinct polygon job, told apart by its `bpp`.
fn gsu_job(tag: u8) -> Arc<rf_core_api::gsu_poly::PolyJob> {
    Arc::new(rf_core_api::gsu_poly::PolyJob {
        bpp: tag,
        ..Default::default()
    })
}

fn tags(jobs: &[Arc<rf_core_api::gsu_poly::PolyJob>]) -> Vec<u8> {
    jobs.iter().map(|j| j.bpp).collect()
}

#[test]
fn gsu_jobs_from_a_dropped_frame_ride_on_the_next_sent_one() {
    let mut carried = Vec::new();
    // Frame 1 is dropped (cap reached): its job is kept, not lost.
    assert!(carry_gsu_jobs(&mut carried, vec![gsu_job(1)], false).is_empty());
    // Frame 2 is sent: it carries frame 1's job, then its own.
    let sent = carry_gsu_jobs(&mut carried, vec![gsu_job(2)], true);
    assert_eq!(tags(&sent), [1, 2]);
    assert!(carried.is_empty());
    // Many dropped frames: only the newest GSU_JOBS_CARRIED survive.
    for t in 3..10 {
        carry_gsu_jobs(&mut carried, vec![gsu_job(t)], false);
    }
    assert_eq!(
        tags(&carry_gsu_jobs(&mut carried, Vec::new(), true)),
        [7, 8, 9]
    );
}

#[test]
fn a_frame_the_ui_skips_hands_its_gsu_jobs_to_the_painted_one() {
    let mut older = empty_frame_msg();
    older.gsu_poly_jobs = vec![gsu_job(1), gsu_job(2)];
    let mut newer = empty_frame_msg();
    newer.gsu_poly_jobs = vec![gsu_job(3), gsu_job(4)];
    merge_skipped_frame_jobs(&mut newer, older);
    assert_eq!(tags(&newer.gsu_poly_jobs), [2, 3, 4]);
}

fn empty_frame_msg() -> FrameMsg {
    FrameMsg {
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
        rgba: Vec::new(),
        line_palettes: Vec::new(),
        width: 0,
        height: 0,
        frame_count: 0,
        last_scanline: None,
        bg_rgba: Vec::new(),
        sprite_rgba: Vec::new(),
        margin_sprites: Vec::new(),
        hud_dots: Vec::new(),
        margin_draw: None,
        presentation: None,
        scene: None,
        interp: None,
        copies_refused_by_hooks: false,
        oam: Box::new([0u8; 256]),
        audio_traces: Vec::new(),
        coverage: None,
        rebuild: None,
        naming: None,
        hooks: None,
        snes: None,
        vram: Box::new([0u8; 0x1000]),
        cpu_regs: Box::new(rf_core_api::CpuRegs::None),
        palette_ram: Box::new([0u8; 32]),
        wram: Box::new([0u8; 0x0800]),
        camera_search: None,
        items: Vec::new(),
        prg_ram: Box::new([0u8; 0x2000]),
        sprite_height_px: 8,
        mode7: None,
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

/// Ticket W14-20 defect 1, acceptance criterion 1: stall the receiver
/// (never call `recv`/`try_recv`) and push far more frames than
/// `MAX_PENDING_FRAMES` through [`publish_frame`] — the exact function
/// `core_thread_main`'s send site calls. Before this ticket the
/// channel behind this was `mpsc::channel()` (unbounded): this test
/// would have piled up all 1000 messages (and their `RGBA`/VRAM/WRAM/
/// OAM allocations) with nothing bounding either the count or the
/// bytes — the exact shape of the measured 15 MB/s RSS growth.
#[test]
fn publish_frame_drops_once_max_pending_frames_are_unconsumed() {
    let (frame_tx, frame_rx) = mpsc::channel();
    let pending_frames = AtomicUsize::new(0);
    let mut dropped = 0u64;
    let mut last_log = Instant::now();

    for _ in 0..1000 {
        publish_frame(
            &frame_tx,
            &pending_frames,
            None,
            &mut dropped,
            &mut last_log,
            empty_frame_msg(),
        )
        .expect("the receiver is never dropped in this test");
    }

    assert_eq!(
        pending_frames.load(Ordering::Acquire),
        MAX_PENDING_FRAMES,
        "the shared counter must never exceed MAX_PENDING_FRAMES, no matter how many \
         frames were offered"
    );
    let queued = frame_rx.try_iter().count();
    assert_eq!(
        queued, MAX_PENDING_FRAMES,
        "the channel itself must hold at most MAX_PENDING_FRAMES messages — a stalled \
         receiver must not let it grow to 1000"
    );
}

/// Ticket W14-20 defect 2, acceptance criterion 2: the waker fires
/// exactly once per frame [`publish_frame`] actually delivers — not
/// once per call (a dropped frame, per the test above, must not wake
/// anyone for a picture the UI will never see) and not more than once
/// per delivered frame.
#[test]
fn publish_frame_calls_the_waker_once_per_delivered_frame() {
    let (frame_tx, frame_rx) = mpsc::channel();
    let pending_frames = AtomicUsize::new(0);
    let mut dropped = 0u64;
    let mut last_log = Instant::now();
    let wake_calls = Arc::new(AtomicU64::new(0));
    let counting_waker = {
        let wake_calls = Arc::clone(&wake_calls);
        move || {
            wake_calls.fetch_add(1, Ordering::AcqRel);
        }
    };

    // Drain after every send, so every one of these is a genuine
    // delivery rather than hitting the drop cap above.
    for _ in 0..5 {
        publish_frame(
            &frame_tx,
            &pending_frames,
            Some(&counting_waker),
            &mut dropped,
            &mut last_log,
            empty_frame_msg(),
        )
        .expect("the receiver is never dropped in this test");
        assert!(
            matches!(frame_rx.try_recv(), Ok(CoreEvent::Frame(_))),
            "publish_frame must have actually sent a frame this call"
        );
        // Mirror `app::pump_core_events`'s own contract: every
        // delivered `CoreEvent::Frame` a consumer drains must release
        // its slot back, or `pending_frames` would climb to
        // `MAX_PENDING_FRAMES` after just two iterations here and
        // start dropping frames 3 through 5 for the wrong reason.
        pending_frames.fetch_sub(1, Ordering::AcqRel);
    }

    assert_eq!(
        wake_calls.load(Ordering::Acquire),
        5,
        "the waker must fire exactly once per delivered frame"
    );
}

#[test]
fn shared_input_frame_defaults_to_empty() {
    let shared = SharedInputFrame::new();
    assert_eq!(shared.load(), InputFrame::empty());
}

#[test]
fn shared_input_frame_store_load_round_trips_all_four_ports() {
    let shared = SharedInputFrame::new();
    let frame = InputFrame {
        ports: [0x00FF, 0xABCD, 0x1234, 0xFFFF],
    };
    shared.store(frame);
    assert_eq!(shared.load(), frame);
}

#[test]
fn shared_input_frame_default_trait_matches_new() {
    let shared = SharedInputFrame::default();
    assert_eq!(shared.load(), InputFrame::empty());
}

#[test]
fn guarded_loop_stop_sends_no_crash_report() {
    let (evt_tx, evt_rx) = mpsc::channel();
    let mut calls = 0;
    run_guarded_loop(&evt_tx, move || {
        calls += 1;
        if calls >= 3 {
            LoopControl::Stop
        } else {
            LoopControl::Continue
        }
    });
    assert!(
        evt_rx.try_recv().is_err(),
        "an ordinary Stop must not produce a CoreEvent::Crashed"
    );
}

/// FM-01, ticket acceptance criterion 4: inject a panic on the core
/// thread, assert `catch_unwind` contains it (the spawned thread's own
/// closure returns normally, does NOT itself panic), a structured
/// crash report reaches the UI-side channel, and it carries a
/// non-empty trace tail. This is the test the ticket explicitly
/// demands, and it is written so it would FAIL if `run_guarded_loop`'s
/// `catch_unwind` were removed: without containment, the spawned
/// thread's closure would itself panic and unwind out (making
/// `handle.join()` return `Err`), and no `CoreEvent::Crashed` would
/// ever be sent (the `recv_timeout` below would time out).
#[test]
fn injected_panic_on_core_thread_is_caught_and_reported_with_trace_tail() {
    let (evt_tx, evt_rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        install_panic_capture_hook();
        run_guarded_loop(&evt_tx, move || {
            panic!("FM-01 injected core panic (test)");
        });
    });

    // **A liveness bound, not a performance assertion.** This waits
    // on a path whose expensive step is `Backtrace::force_capture()`
    // inside the panic hook — full symbolization, which in a debug
    // build is not fast. Unloaded the whole test takes ~0.7 s, and
    // the old 5 s bound was therefore a claim that the machine would
    // never be more than ~7x busy. It failed three times on
    // 2026-08-25 (W10-01/W10-03), every time with a release build or
    // the wgpu render tests running alongside, and never once when
    // run alone — a red test that meant "this laptop is busy".
    //
    // What the ticket actually demands is that a contained panic
    // REPORTS rather than vanishing; if `catch_unwind` were removed
    // the channel would never produce anything and this would still
    // fail, just later. So the bound is generous on purpose.
    let evt = evt_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("core thread must report a crash before halting, not just vanish");
    match evt {
        CoreEvent::Crashed(report) => {
            assert!(
                report.message.contains("FM-01 injected core panic"),
                "message was: {}",
                report.message
            );
            assert!(
                !report.trace_tail.trim().is_empty(),
                "trace tail must be captured, not empty — a no-op catch_unwind-less \
                 implementation could not produce this"
            );
            assert!(
                report.location.is_some(),
                "panic hook must have recorded a source location"
            );
        }
        CoreEvent::Frame(_) => panic!("expected a crash report, got an ordinary frame"),
        CoreEvent::CanvasSnapshot(_) => {
            panic!("expected a crash report, got a canvas snapshot")
        }
        CoreEvent::WorkRam(_) => panic!("expected a crash report, got a RAM snapshot"),
        CoreEvent::CameraFound(_) => panic!("expected a crash report, got a camera"),
        CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
            panic!("unexpected scout-settings event")
        }
        CoreEvent::WidescreenDecisions(_) => {
            panic!("expected a crash report, got widescreen decisions")
        }
        CoreEvent::Achievement(_)
        | CoreEvent::RaRefused(_)
        | CoreEvent::RaHardcore(_)
        | CoreEvent::RaPaused
        | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
    }

    // The spawned thread's own top-level closure must return
    // normally: the panic was contained *inside* run_guarded_loop, not
    // propagated past it. This is the assertion that fails outright
    // (Err) if `catch_unwind` is ever removed from `run_guarded_loop`.
    assert!(
        handle.join().is_ok(),
        "core thread must not itself panic — catch_unwind must contain it (FM-01)"
    );

    // Host/test process is demonstrably still alive and able to keep
    // running further code after the crash — the point of FM-01
    // ("host/UI threads unaffected").
    let (tx2, rx2) = mpsc::channel::<()>();
    drop(tx2);
    assert!(
        rx2.recv().is_err(),
        "process is still executing normally post-crash"
    );
}

/// Minimal synthetic NROM, same layout `crate::stepper`'s own tests
/// use: all-zero PRG means the reset vector resolves to `$0000`, which
/// is zeroed RAM (`BRK`) — a deterministic infinite loop that steps
/// forever without needing real game code.
type RewindRun = (
    std::collections::HashMap<u64, u64>,
    Vec<(u64, u64)>,
    RewindStatus,
);

/// Ticket W20-13: run with rewind on, then step back. Returns the
/// per-frame fingerprints of the forward run, the rewound frames, and
/// the last ring status.
fn run_then_rewind(steps: usize) -> Option<RewindRun> {
    let rom = rf_scroller_rom()?;
    let core = spawn(rom).expect("fixture spawns");
    core.cmd_tx
        .send(CoreCommand::SetRewind(Some(
            rf_state::RewindConfig::enabled(10, 50),
        )))
        .unwrap();
    core.cmd_tx.send(CoreCommand::Resume).unwrap();
    let mut seen = std::collections::HashMap::new();
    let mut status = None;
    while let Some(m) = next_frame(&core, Duration::from_secs(10)) {
        seen.insert(m.frame_count, fnv64(&m.rgba));
        status = m.rewind;
        if m.frame_count >= 240 {
            break;
        }
    }
    core.cmd_tx.send(CoreCommand::Pause).unwrap();
    while next_frame(&core, Duration::from_millis(150)).is_some() {}
    let mut rewound = Vec::new();
    for _ in 0..steps {
        core.cmd_tx.send(CoreCommand::RewindStep).unwrap();
        if let Some(m) = next_frame(&core, Duration::from_secs(5)) {
            rewound.push((m.frame_count, fnv64(&m.rgba)));
        }
    }
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
    Some((seen, rewound, status?))
}

/// Ticket W20-13 (`docs/design/UX_WAVE_20.md` §5): the mechanics — a
/// ring fills while running, and each step goes further back and shows
/// a frame. Skips when the fixture is not built.
#[test]
fn rewind_fills_while_running_and_each_step_goes_further_back() {
    let Some((seen, rewound, status)) = run_then_rewind(5) else {
        eprintln!("SKIP: RF-Scroller fixture not built");
        return;
    };
    assert!(
        status.len >= 10,
        "the ring filled while running: {status:?}"
    );
    assert!(status.bytes > 0);
    assert!(seen.len() > 100, "the forward run delivered frames");
    let frames: Vec<u64> = rewound.iter().map(|(f, _)| *f).collect();
    assert_eq!(frames.len(), 5, "every step showed a frame: {frames:?}");
    assert!(
        frames.windows(2).all(|w| w[1] < w[0]),
        "further back each step: {frames:?}"
    );
}

/// Ticket W20-13 acceptance 3: rewinding restores the machine EXACTLY
/// — with no input, the frame a rewind step renders is byte-identical
/// to the frame first played at that number. Red (and `#[ignore]`d as
/// known-red evidence) until main's W2-22 saved `Ppu::line_buffer`;
/// green since the 2026-10-06 merge. Requires at least 5 compared
/// frames, so it cannot pass by comparing nothing.
#[test]
fn rewinding_shows_exactly_the_frame_that_was_originally_rendered() {
    let Some((seen, rewound, _)) = run_then_rewind(10) else {
        eprintln!("SKIP: RF-Scroller fixture not built");
        return;
    };
    let mut compared = 0;
    for (frame, hash) in &rewound {
        if let Some(original) = seen.get(frame) {
            assert_eq!(
                original, hash,
                "frame {frame} after rewinding differs from when it was first played"
            );
            compared += 1;
        }
    }
    assert!(
        compared >= 5,
        "compared only {compared} rewound frames: {rewound:?}"
    );
}

/// Ticket W20-17: an NROM that spins on `JMP $8000` forever, so the
/// PC at every frame boundary is exactly $8000 — a wait loop that
/// never ends, for proving the loading fast-forward wiring.
fn spinning_nrom() -> Vec<u8> {
    let mut data = synthetic_nrom();
    let prg = 16;
    data[prg..prg + 3].copy_from_slice(&[0x4C, 0x00, 0x80]); // JMP $8000
                                                             // Reset vector -> $8000 (16 KiB PRG mirrored at $C000; vector at $FFFC).
    data[prg + 0x3FFC] = 0x00;
    data[prg + 0x3FFD] = 0x80;
    data
}

/// Ticket W20-17 (FR-ENH-008): with a declared wait loop matching, the
/// core reports it as fast-forwarded and runs with pacing OFF (read from
/// `FrameMsg::paced`); switched off, it reports nothing and is paced
/// again. Pacing only — what the CPU executes is untouched by
/// construction (`rf_enhance::loading` is handed a read-only peek).
#[test]
fn a_matching_wait_loop_runs_unpaced_and_is_reported() {
    let core = spawn(spinning_nrom()).expect("spawns");
    let wait = rf_profiles::schema::WaitLoop {
        pc: 0x8000,
        until: rf_profiles::schema::UntilSpec {
            addr: 0x0000,
            equals: 1,
        },
        label: "spin".to_string(),
    };
    core.cmd_tx
        .send(CoreCommand::SetLoadingFastForward(Some(vec![wait])))
        .unwrap();
    core.cmd_tx.send(CoreCommand::Resume).unwrap();
    // The last frame seen in a window: whether it was paced, and what
    // loop (if any) it reported. Pacing is read from the frame itself,
    // not inferred from frames-per-second, which a debug build under a
    // loaded test run cannot make reliable.
    let last_in = |core: &CoreHandle, d: Duration| {
        let start = std::time::Instant::now();
        let mut last = None;
        while start.elapsed() < d {
            if let Some(m) = next_frame(core, Duration::from_millis(100)) {
                last = Some((m.paced, m.loading.clone()));
            }
        }
        last.expect("frames arrive")
    };
    let (paced, label) = last_in(&core, Duration::from_millis(500));
    assert_eq!(
        label.as_deref(),
        Some("spin"),
        "reported as fast-forwarding"
    );
    assert!(!paced, "a matching wait loop runs unpaced");
    core.cmd_tx
        .send(CoreCommand::SetLoadingFastForward(None))
        .unwrap();
    let (paced, label) = last_in(&core, Duration::from_millis(500));
    assert_eq!(label, None, "off: nothing reported");
    assert!(paced, "off: paced again");
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

fn synthetic_nrom() -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&rf_cart::nes::INES_MAGIC);
    data.push(1); // 1x16KiB PRG
    data.push(1); // 1x8KiB CHR
    data.extend_from_slice(&[0u8; 10]); // mapper 0, iNES 1.0
    data.extend(vec![0u8; 16 * 1024]);
    data.extend(vec![0u8; 8 * 1024]);
    data
}

/// A hand-assembled NROM program that writes ONE known sprite (Y=50,
/// tile=7, attr=0, X=100) into OAM slot 0 via an `$2003`/`$2004`
/// write sequence, then loops forever — same opcode layout/verification
/// discipline as `crates/retroforge/tests/sprite_overlay_mode_
/// invariant.rs`'s own (larger) OAM-writing fixture, trimmed to one
/// sprite since this test only needs *some* non-zero OAM content to
/// discriminate "forwarded" from "always zero" (see the test's own
/// doc). Opcodes: `A9` LDA#, `8D` STA abs, `4C` JMP abs — the exact
/// same three already verified working in that sibling fixture.
///
/// | Addr  | Bytes       | Instruction             |
/// |-------|-------------|-------------------------|
/// | $8000 | A9 00       | LDA #$00                |
/// | $8002 | 8D 03 20    | STA $2003 (OAMADDR = 0) |
/// | $8005 | A9 32       | LDA #$32 (Y = 50)       |
/// | $8007 | 8D 04 20    | STA $2004                |
/// | $800A | A9 07       | LDA #$07 (tile = 7)     |
/// | $800C | 8D 04 20    | STA $2004                |
/// | $800F | A9 00       | LDA #$00 (attr = 0)     |
/// | $8011 | 8D 04 20    | STA $2004                |
/// | $8014 | A9 64       | LDA #$64 (X = 100)      |
/// | $8016 | 8D 04 20    | STA $2004                |
/// | $8019 | 4C 19 80    | forever: JMP forever     |
#[rustfmt::skip]
const OAM_WRITE_PROGRAM: &[(u16, &[u8])] = &[
    (0x8000, &[0xA9, 0x00]),
    (0x8002, &[0x8D, 0x03, 0x20]),
    (0x8005, &[0xA9, 0x32]),
    (0x8007, &[0x8D, 0x04, 0x20]),
    (0x800A, &[0xA9, 0x07]),
    (0x800C, &[0x8D, 0x04, 0x20]),
    (0x800F, &[0xA9, 0x00]),
    (0x8011, &[0x8D, 0x04, 0x20]),
    (0x8014, &[0xA9, 0x64]),
    (0x8016, &[0x8D, 0x04, 0x20]),
    (0x8019, &[0x4C, 0x19, 0x80]),
];

fn oam_write_nrom() -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&rf_cart::nes::INES_MAGIC);
    data.push(1); // 1x16KiB PRG
    data.push(1); // 1x8KiB CHR
    data.extend_from_slice(&[0u8; 10]); // mapper 0, iNES 1.0

    let mut prg = vec![0u8; 16 * 1024];
    for (addr, bytes) in OAM_WRITE_PROGRAM {
        let offset = (*addr - 0x8000) as usize;
        prg[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
    prg[0x3FFC] = 0x00; // reset vector low  -> $8000
    prg[0x3FFD] = 0x80; // reset vector high
    data.extend(prg);
    data.extend(vec![0u8; 8 * 1024]);
    data
}

/// Ticket W4-06a: `FrameMsg::oam` must carry the CORE's real OAM
/// content, not a zeroed placeholder that happens to look plausible.
/// `synthetic_nrom` above (all-zero, `BRK`-forever) can't discriminate
/// this — it never writes OAM at all, so "forwarded correctly" and
/// "field never wired up" would look identical (all zero either way,
/// the exact trap `step_frame_command_also_delivers_bg_layer_content_
/// not_just_size`'s own doc warns about for `bg_rgba`). `oam_write_nrom`
/// writes a real, known, non-zero sprite via genuine `$2003`/`$2004`
/// bus writes, so this test fails if `core_thread_main`'s `oam: Box::
/// new(*stepper.oam())` line is ever dropped or reads the wrong slot.
#[test]
fn step_frame_command_delivers_real_oam_content_not_a_zeroed_placeholder() {
    let core = spawn(oam_write_nrom()).expect("OAM-writing NROM must spawn a core thread");
    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must accept a StepFrame command");
    let evt = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a stepped frame must be delivered");
    match evt {
        CoreEvent::Frame(msg) => {
            assert_eq!(
                &msg.oam[0..4],
                &[50, 7, 0, 100],
                "OAM slot 0 must carry the exact bytes the fixture wrote \
                 (Y=50, tile=7, attr=0, X=100), not zeros: {:?}",
                &msg.oam[0..8]
            );
            assert!(
                msg.oam[4..].iter().all(|&b| b == 0),
                "only slot 0 was written — every other slot must stay zero, \
                 not leak slot 0's bytes across the whole array"
            );
        }
        CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
        CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
        CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
        CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
        CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
            panic!("unexpected scout-settings event")
        }
        CoreEvent::WidescreenDecisions(_) => {
            panic!("expected a frame, got widescreen decisions")
        }
        CoreEvent::Achievement(_)
        | CoreEvent::RaRefused(_)
        | CoreEvent::RaHardcore(_)
        | CoreEvent::RaPaused
        | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
    }

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W2-14, and **the test whose absence let the bug ship**: a
/// `StepFrame` command must put a real `CoreEvent::Frame` on the
/// channel. Before the fix, the step advanced the machine and rendered
/// into the sink, then discarded it — the only send site sat inside
/// `tick_running_with_input`'s `true` branch, unreachable while
/// Paused — so this `recv_timeout` would time out.
///
/// `EmuStepper`'s own state machine and the FM-01 panic path were both
/// well covered; the *seam* between a command and a delivered frame
/// was not, and that is exactly where the defect lived.
#[test]
fn step_frame_command_delivers_a_frame_to_the_ui() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must accept a StepFrame command");

    let evt = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a stepped frame must be SENT to the UI, not just rendered and dropped");
    match evt {
        CoreEvent::Frame(msg) => {
            assert_eq!(
                msg.width * msg.height * 4,
                msg.rgba.len(),
                "RGBA buffer must match its declared dimensions"
            );
            assert!(msg.width > 0 && msg.height > 0);
        }
        CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
        CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
        CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
        CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
        CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
            panic!("unexpected scout-settings event")
        }
        CoreEvent::WidescreenDecisions(_) => {
            panic!("expected a frame, got widescreen decisions")
        }
        CoreEvent::Achievement(_)
        | CoreEvent::RaRefused(_)
        | CoreEvent::RaHardcore(_)
        | CoreEvent::RaPaused
        | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
    }

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W3-03: `FanoutSink` (named `DualSink` until ticket W4-01 added
/// its third leg) must actually reach `FrameMsg`'s `bg_rgba` field with
/// real content, not just a correctly-sized buffer — `LayeredFrame::new()`
/// pre-allocates both buffers at the full frame size, so a length-only
/// assertion would pass even if `FanoutSink::video_scanline` never
/// forwarded to `layers` at all (the exact silent-drop-at-a-wrapper
/// failure mode `stepper::CountingSink`'s own doc warns about for
/// `overlay_scanline`). Mutation-verified: commenting out
/// `FanoutSink::video_scanline`'s `self.layers.video_scanline(y,
/// pixels)` forward makes this FAIL.
///
/// Two `StepFrame`s, not one: a fresh core's first frame is the
/// pre-render-scanline boot artifact with **zero visible scanlines
/// drained** (`stepper.rs`'s `running_keeps_the_reported_scanline_
/// updating` test documents this same trap) — asserting against that
/// frame would fail for the wrong reason regardless of wiring.
///
/// Only `bg_rgba` is checked for content: this synthetic NROM never
/// enables rendering (`$2001`/PPUMASK stays 0), so every pixel is
/// `PixelLayer::Backdrop` (routes into `bg_rgba`, per `layers.rs`'s
/// module doc) and `sprite_rgba` legitimately stays all-transparent —
/// asserting sprite content here would need a sprite-enabling fixture
/// like `sprite_overlay_mode_invariant.rs`'s.
#[test]
fn step_frame_command_also_delivers_bg_layer_content_not_just_size() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    // Ticket W3-03a: extraction is opt-in now, so this test asks for it
    // first. `layer_extraction_is_off_until_asked_for` below is the
    // other half — without it, "the toggle works" and "the toggle is
    // ignored" would look identical from here.
    core.cmd_tx
        .send(CoreCommand::SetLayerExtraction(true))
        .expect("core thread must accept SetLayerExtraction");
    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must accept a StepFrame command");
    let _boot_artifact_frame = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("first stepped frame must be delivered");

    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must accept a second StepFrame command");
    let evt = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("second stepped frame must be delivered");
    match evt {
        CoreEvent::Frame(msg) => {
            assert_eq!(msg.bg_rgba.len(), msg.rgba.len());
            assert_eq!(msg.sprite_rgba.len(), msg.rgba.len());
            assert!(
                msg.bg_rgba.chunks_exact(4).any(|px| px[3] == 0xFF),
                "bg layer must carry at least one opaque pixel from a real \
                 steady-state frame — an all-transparent buffer here means \
                 FanoutSink is not actually forwarding to `layers`"
            );
        }
        CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
        CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
        CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
        CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
        CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
            panic!("unexpected scout-settings event")
        }
        CoreEvent::WidescreenDecisions(_) => {
            panic!("expected a frame, got widescreen decisions")
        }
        CoreEvent::Achievement(_)
        | CoreEvent::RaRefused(_)
        | CoreEvent::RaHardcore(_)
        | CoreEvent::RaPaused
        | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
    }

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W3-03a, acceptance criterion 1: a closed debug window costs
/// nothing on the frame path.
///
/// The *cost* is measured in `tests/frame_bundle_perf.rs`; what is
/// asserted here is the mechanism that produces it — that no layer
/// buffers are cloned into `FrameMsg` at all until someone asks. Both
/// halves are needed: this test and the one above fail in opposite
/// directions, so an implementation that ignored the toggle either way
/// is caught.
#[test]
fn layer_extraction_is_off_until_asked_for() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must accept a StepFrame command");
    let evt = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("stepped frame must be delivered");
    match evt {
        CoreEvent::Frame(msg) => {
            assert!(
                !msg.rgba.is_empty(),
                "the main frame must still be produced — this gates the LAYER split only"
            );
            assert!(
                msg.bg_rgba.is_empty() && msg.sprite_rgba.is_empty(),
                "no layer data may be cloned before SetLayerExtraction(true): got \
                 {} bg bytes and {} sprite bytes",
                msg.bg_rgba.len(),
                msg.sprite_rgba.len()
            );
        }
        CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
        CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
        CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
        CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
        CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
            panic!("unexpected scout-settings event")
        }
        CoreEvent::WidescreenDecisions(_) => {
            panic!("expected a frame, got widescreen decisions")
        }
        CoreEvent::Achievement(_)
        | CoreEvent::RaRefused(_)
        | CoreEvent::RaHardcore(_)
        | CoreEvent::RaPaused
        | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
    }

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W4-01, acceptance criterion 2: a stepped frame must reach
/// `CoreHandle::frame_bundle`, not just the `FrameMsg` channel — the
/// same "silently drop at a wrapper" failure mode `FanoutSink`'s own
/// doc and `step_frame_command_also_delivers_bg_layer_content_not_just_size`
/// above both guard against, now for the third leg
/// (`bundle_writer.publish`). Mutation-verified: commenting out the
/// `bundle_writer.publish(...)` call in `core_thread_main` leaves
/// `frame_bundle.latest().frame_count` stuck at 0 while `FrameMsg`
/// keeps arriving normally — this test is what would catch that.
#[test]
fn step_frame_command_also_publishes_a_matching_frame_bundle() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    assert_eq!(
        core.frame_bundle.latest().frame_count,
        0,
        "before any frame is stepped, the reader must see the FrameBundle::empty() seed"
    );

    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must accept a StepFrame command");
    let evt = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a stepped frame must be delivered");
    let msg_frame_count = match evt {
        CoreEvent::Frame(msg) => msg.frame_count,
        CoreEvent::Crashed(r) => panic!("expected a frame, got a crash: {}", r.message),
        CoreEvent::CanvasSnapshot(_) => panic!("expected a frame, got a canvas snapshot"),
        CoreEvent::WorkRam(_) => panic!("expected a frame, got a RAM snapshot"),
        CoreEvent::CameraFound(_) => panic!("expected a frame, got a camera"),
        CoreEvent::ScoutFindProgress(_) | CoreEvent::ScoutFound(_) => {
            panic!("unexpected scout-settings event")
        }
        CoreEvent::WidescreenDecisions(_) => {
            panic!("expected a frame, got widescreen decisions")
        }
        CoreEvent::Achievement(_)
        | CoreEvent::RaRefused(_)
        | CoreEvent::RaHardcore(_)
        | CoreEvent::RaPaused
        | CoreEvent::RaList(_) => panic!("unexpected RetroAchievements event"),
    };

    let bundle = core.frame_bundle.latest();
    assert_eq!(
        bundle.frame_count, msg_frame_count,
        "the published FrameBundle must carry the same frame_count as the \
         FrameMsg delivered for the same step"
    );
    assert_eq!(bundle.width, rf_renderer::frame::NES_WIDTH as u16);
    assert_eq!(bundle.height, rf_renderer::frame::NES_HEIGHT as u16);
    assert_eq!(
        bundle.video.len(),
        bundle.width as usize * bundle.height as usize
    );

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W4-01: "triple-buffered FrameBundle to render/debug
/// threads" (plural) — two independent clones of the reader handle
/// (standing in for a render thread and a debug panel) must each
/// independently see the same published bundle, neither one
/// interfering with the other or with the writer.
#[test]
fn frame_bundle_reader_can_be_cloned_for_multiple_independent_consumers() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    let render_reader = core.frame_bundle.clone();
    let debug_reader = core.frame_bundle.clone();

    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must accept a StepFrame command");
    core.evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a stepped frame must be delivered");

    assert_eq!(
        render_reader.latest().frame_count,
        core.frame_bundle.latest().frame_count
    );
    assert_eq!(
        debug_reader.latest().frame_count,
        core.frame_bundle.latest().frame_count
    );

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Same seam for the scanline stepper — it renders a *partial* frame
/// (the new scanline over the previous frame's content, since
/// `FrameBuffer` has no clear step), but it must still be delivered.
#[test]
fn step_scanline_command_delivers_a_frame_to_the_ui() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    core.cmd_tx
        .send(CoreCommand::StepScanline)
        .expect("core thread must accept a StepScanline command");

    let evt = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a stepped scanline must also deliver a frame to the UI");
    assert!(matches!(evt, CoreEvent::Frame(_)));

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W3-05a: `SetSpriteOverlay` must be accepted like any other
/// command and must not itself break the ordinary step pipeline — sent
/// immediately before a `StepFrame`, the frame must still arrive.
#[test]
fn set_sprite_overlay_command_does_not_disrupt_stepping() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    core.cmd_tx
        .send(CoreCommand::SetSpriteOverlay(true))
        .expect("core thread must accept SetSpriteOverlay");
    core.cmd_tx
        .send(CoreCommand::StepFrame)
        .expect("core thread must still accept StepFrame afterward");

    let evt = core
        .evt_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a stepped frame must still be delivered after toggling the overlay");
    assert!(matches!(evt, CoreEvent::Frame(_)));

    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W36-03: record, stop recording, turn Rebuild on: the atlas is
/// built from what the session recorded, installed on the core thread,
/// and its counters come back on frame messages; off drops it.
#[test]
fn rebuild_builds_from_recorded_coverage_installs_and_reports() {
    rebuild_toggle_round_trip(synthetic_nrom());
}

/// 16 KiB NROM that counts forever (`INX ; JMP $C000`), reset vector
/// `$C000`. `tag` makes the image (and so its cache entries) unique.
fn counting_nrom(tag: u8) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&rf_cart::nes::INES_MAGIC);
    data.push(1);
    data.push(1);
    data.extend_from_slice(&[0u8; 10]);
    let mut prg = vec![0xEAu8; 16 * 1024];
    prg[0..4].copy_from_slice(&[0xE8, 0x4C, 0x00, 0xC0]);
    prg[0x100] = tag;
    prg[0x3FFC..0x3FFE].copy_from_slice(&0xC000u16.to_le_bytes());
    data.extend(prg);
    data.extend(vec![0u8; 8 * 1024]);
    data
}

/// 32 KiB LoROM that loops `NOP ; BRA -3` from its reset vector.
fn counting_lorom(tag: u8) -> Vec<u8> {
    let mut rom = synthetic_lorom();
    rom[0..3].copy_from_slice(&[0xEA, 0x80, 0xFD]);
    rom[0x100] = tag;
    rom
}

/// Run `image` with Rebuild on and nothing recorded by the player until
/// `done` accepts the status, returning every distinct status heard and
/// the number of frames stepped.
fn run_cold(
    image: Vec<u8>,
    done: impl Fn(&crate::rebuild::RebuildStatus) -> bool,
) -> (Vec<crate::rebuild::RebuildStatus>, u32) {
    let core = spawn(image).expect("synthetic cartridge must spawn a core thread");
    let send = |c| core.cmd_tx.send(c).expect("accepted");
    send(CoreCommand::SetRebuild(true));
    let mut heard: Vec<crate::rebuild::RebuildStatus> = Vec::new();
    let mut frames = 0;
    'run: for _ in 0..3000 {
        send(CoreCommand::StepFrame);
        let CoreEvent::Frame(msg) = core
            .evt_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("frame")
        else {
            continue;
        };
        core.pending_frames.fetch_sub(1, Ordering::AcqRel);
        frames += 1;
        if let Some(r) = msg.rebuild {
            // Counters change every refresh; keep the first of each shape.
            let same =
                |a: &crate::rebuild::RebuildStatus, b: &crate::rebuild::RebuildStatus| match (a, b)
                {
                    (
                        crate::rebuild::RebuildStatus::On(x),
                        crate::rebuild::RebuildStatus::On(y),
                    ) => x.swaps == y.swaps && x.source == y.source,
                    _ => a == b,
                };
            let stop = done(&r);
            if heard.last().is_none_or(|l| !same(l, &r)) {
                heard.push(r);
            }
            if stop {
                break 'run;
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
    (heard, frames)
}

/// Ticket W37-01: Rebuild on a cold ROM, nothing recorded. The game keeps
/// stepping while the first (vectors-only) atlas builds; the atlas grows
/// from coverage the core records underneath and is swapped in at a frame
/// boundary; the next session finds the stored atlas at once.
fn cold_rebuild_round_trip(make: fn(u8) -> Vec<u8>, tag: u8) {
    use crate::rebuild::{AtlasSource, RebuildStatus};
    let grown = |s: &RebuildStatus| matches!(s, RebuildStatus::On(i) if i.swaps >= 1);
    let (heard, frames) = run_cold(make(tag), grown);
    assert!(
        !heard.iter().any(|s| matches!(s, RebuildStatus::Failed(_))),
        "{heard:?}"
    );
    let RebuildStatus::On(first) = heard
        .iter()
        .find(|s| matches!(s, RebuildStatus::On(_)))
        .expect("turned on")
    else {
        unreachable!()
    };
    assert_eq!(first.source, AtlasSource::Vectors, "{heard:?}");
    assert_eq!(first.swaps, 0);
    assert!(first.stats.atlas_functions > 0, "{first:?}");
    let Some(RebuildStatus::On(last)) = heard.last() else {
        panic!("never grew: {heard:?}");
    };
    assert!(last.swaps >= 1, "{heard:?}");
    assert_eq!(last.source, AtlasSource::Coverage);
    assert!(last.stats.atlas_functions > 0);
    assert!(
        frames as u64 >= crate::rebuild::GROW_CHECK_FRAMES,
        "grew after {frames} frames"
    );

    // A second session over the same cartridge starts from the cache.
    let (heard, _) = run_cold(make(tag), |s| matches!(s, RebuildStatus::On(_)));
    let Some(RebuildStatus::On(again)) = heard.last() else {
        panic!("second session never turned on: {heard:?}");
    };
    assert_eq!(again.source, AtlasSource::Cached, "{heard:?}");
    assert!(again.stats.atlas_functions >= last.stats.atlas_functions);
}

#[test]
fn rebuild_turns_on_cold_for_an_nes_cartridge_and_the_atlas_grows() {
    cold_rebuild_round_trip(counting_nrom, 0x11);
}

#[test]
fn rebuild_turns_on_cold_for_a_snes_cartridge_and_the_atlas_grows() {
    cold_rebuild_round_trip(counting_lorom, 0x22);
}

/// Turning Rebuild off hands the recorder back: it is disarmed if Rebuild
/// armed it, and left armed (with its log) if the player had.
#[test]
fn rebuild_off_disarms_only_the_recorder_it_armed() {
    use crate::rebuild::RebuildStatus;
    let core = spawn(counting_nrom(0x33)).expect("spawn");
    let send = |c| core.cmd_tx.send(c).expect("accepted");
    let next = |c: &CoreHandle| loop {
        send(CoreCommand::StepFrame);
        let CoreEvent::Frame(msg) = c
            .evt_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("frame")
        else {
            continue;
        };
        c.pending_frames.fetch_sub(1, Ordering::AcqRel);
        return msg;
    };
    // Rebuild alone: the player's coverage summary stays absent.
    send(CoreCommand::SetRebuild(true));
    for _ in 0..5 {
        assert!(next(&core).coverage.is_none(), "not the player's recording");
    }
    // The player arms it too, then Rebuild goes off: still recording.
    send(CoreCommand::SetCoverage(true));
    send(CoreCommand::SetRebuild(false));
    let mut summary = None;
    for _ in 0..40 {
        let m = next(&core);
        summary = summary.or(m.coverage);
    }
    assert!(summary.is_some(), "the player's recorder survived");
    send(CoreCommand::SetCoverage(false));
    let off = (0..20).find_map(|_| next(&core).rebuild);
    assert!(off.is_none() || off == Some(RebuildStatus::Off));
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W36-09: Name functions needs the atlas (a clear refusal without
/// it), then runs on a private copy and reports once: the result arrives
/// on a frame message while the live machine keeps stepping.
#[test]
fn name_functions_refuses_without_an_atlas_then_reports_once() {
    use crate::ai_naming::{NameJob, NamingStatus};
    use crate::rebuild::RebuildStatus;
    let core = spawn(synthetic_nrom()).expect("synthetic cartridge must spawn a core thread");
    let send = |c| core.cmd_tx.send(c).expect("accepted");
    let job = || {
        Box::new(NameJob {
            frames: 10,
            ram: Vec::new(),
            ai: None,
        })
    };
    // The next frame message that carries a naming status.
    let next_naming = |limit: usize| {
        for _ in 0..limit {
            send(CoreCommand::StepFrame);
            let CoreEvent::Frame(msg) = core
                .evt_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("frame")
            else {
                continue;
            };
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            if let Some(n) = msg.naming {
                return Some((n, msg.rebuild));
            }
            thread::sleep(Duration::from_millis(5));
        }
        None
    };

    send(CoreCommand::NameFunctions(job()));
    match next_naming(20) {
        Some((NamingStatus::Failed(why), _)) => assert!(why.contains("Rebuild"), "{why}"),
        other => panic!("expected a refusal, got {other:?}"),
    }

    send(CoreCommand::SetCoverage(true));
    for _ in 0..3 {
        send(CoreCommand::StepFrame);
    }
    send(CoreCommand::SetCoverage(false));
    send(CoreCommand::SetRebuild(true));
    let mut on = false;
    for _ in 0..400 {
        send(CoreCommand::StepFrame);
        let CoreEvent::Frame(msg) = core
            .evt_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("frame")
        else {
            continue;
        };
        core.pending_frames.fetch_sub(1, Ordering::AcqRel);
        if matches!(msg.rebuild, Some(RebuildStatus::On(_))) {
            on = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(on, "Rebuild never turned on");

    send(CoreCommand::NameFunctions(job()));
    let mut running = false;
    let mut done = None;
    for _ in 0..2000 {
        let Some((n, _)) = next_naming(1) else {
            thread::sleep(Duration::from_millis(5));
            continue;
        };
        match n {
            NamingStatus::Running => running = true,
            NamingStatus::Done(o) => {
                done = Some(o);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    // Status is reported per published frame, latest wins: when the
    // worker finishes before the next publish (seen under a loaded full
    // gate, 2026-10-26), Running is coalesced into Done. Either way the
    // run must finish exactly once.
    let _ = running;
    let o = done.expect("the run finishes");
    assert_eq!(o.frames, 10);
    assert!(o.ai.is_empty(), "no AI configuration was sent");
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W36-08b: the same toggle on a SNES cartridge. The core thread
/// builds the 65816 atlas from the session's recording, installs it, and
/// turns it off again; a fresh session starts with Rebuild off.
#[test]
fn rebuild_toggle_works_for_a_snes_cartridge() {
    rebuild_toggle_round_trip(synthetic_lorom());
}

/// 32 KiB LoROM whose reset vector points at `BRA *`.
fn synthetic_lorom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0] = 0x80; // BRA *
    rom[1] = 0xFE;
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x08;
    rom[0x7FFD] = 0x80;
    rom
}

fn rebuild_toggle_round_trip(image: Vec<u8>) {
    use crate::rebuild::RebuildStatus;
    let core = spawn(image).expect("synthetic cartridge must spawn a core thread");
    let send = |c| core.cmd_tx.send(c).expect("accepted");
    send(CoreCommand::SetCoverage(true));
    for _ in 0..3 {
        send(CoreCommand::StepFrame);
    }
    send(CoreCommand::SetCoverage(false));
    send(CoreCommand::SetRebuild(true));
    let mut last = None;
    for _ in 0..400 {
        send(CoreCommand::StepFrame);
        let CoreEvent::Frame(msg) = core
            .evt_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("frame")
        else {
            continue;
        };
        // This test is the UI: acknowledge every frame it takes, or the
        // core drops frames once MAX_PENDING_FRAMES are unconsumed and
        // the next wait times out (the real cause of this test's
        // load-only failures: a slow atlas build needed more frames
        // than the two the channel would carry unacknowledged).
        core.pending_frames.fetch_sub(1, Ordering::AcqRel);
        if let Some(r) = msg.rebuild {
            last = Some(r);
            if matches!(last, Some(RebuildStatus::On(_))) {
                break;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        matches!(last, Some(RebuildStatus::On(_))),
        "never turned on: {last:?}"
    );
    send(CoreCommand::SetRebuild(false));
    // One step per wait, bounded, with a generous timeout: under a
    // loaded test run a single frame can take seconds (gate run
    // 2026-10-25 timed out here at 5 s with one step outstanding).
    let mut off = None;
    for _ in 0..100 {
        send(CoreCommand::StepFrame);
        let CoreEvent::Frame(msg) = core
            .evt_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("frame")
        else {
            continue;
        };
        // This test is the UI: acknowledge every frame it takes, or the
        // core drops frames once MAX_PENDING_FRAMES are unconsumed and
        // the next wait times out (the real cause of this test's
        // load-only failures: a slow atlas build needed more frames
        // than the two the channel would carry unacknowledged).
        core.pending_frames.fetch_sub(1, Ordering::AcqRel);
        if msg.rebuild.is_some() {
            off = msg.rebuild;
            break;
        }
    }
    assert_eq!(off, Some(RebuildStatus::Off));
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// Ticket W36-05: Lua function hooks load on the core thread, resolve
/// against the atlas once Rebuild installs one, fire on the NMI entry and
/// report active/inactive hooks and their event count back as panel
/// lines. The Lua state is built and used on the core thread only.
#[test]
fn lua_function_hooks_load_resolve_fire_and_report_on_the_core_thread() {
    use rf_core_api::{EmulatorCore as _, InputFrame, ResetKind};
    // NMI on, a long spin, and an NMI handler (`INC $12; RTI`) at $8060.
    let mut ines = vec![0u8; 16];
    ines[0..4].copy_from_slice(b"NES\x1a");
    ines[4] = 1;
    ines[5] = 1;
    let mut prg = vec![0xEAu8; 0x4000];
    let code: [(usize, &[u8]); 3] = [
        (
            0x00,
            &[
                0xA9, 0x80, 0x8D, 0x00, 0x20, 0x20, 0x20, 0x80, 0x4C, 0x05, 0x80,
            ],
        ),
        (
            0x20,
            &[
                0xA0, 0x00, 0xA2, 0x00, 0xE8, 0xD0, 0xFD, 0xC8, 0xD0, 0xF8, 0x60,
            ],
        ),
        (0x60, &[0xE6, 0x12, 0x40]),
    ];
    for (off, b) in code {
        prg[off..off + b.len()].copy_from_slice(b);
    }
    prg[0x3FFA..0x3FFC].copy_from_slice(&0x8060u16.to_le_bytes());
    prg[0x3FFC..0x3FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    ines.extend(prg);
    ines.extend(vec![0u8; 0x2000]);

    // The recipe row is observed the way a recipe author would: record,
    // build the atlas, take the function the NMI vector targets.
    struct Quiet;
    impl rf_core_api::CoreSink for Quiet {
        fn video_scanline(&mut self, _y: u16, _p: &[rf_core_api::PpuPixel]) {}
        fn audio(&mut self, _s: &[i16]) {}
        fn event(&mut self, _e: rf_core_api::CoreEvent) {}
    }
    let mut rec = rf_nes::core::NesCore::from_ines_bytes(&ines).expect("loads");
    rec.set_coverage_recording(true);
    rec.reset(ResetKind::Hard);
    for _ in 0..40 {
        rec.run_frame(&InputFrame::empty(), &mut Quiet);
    }
    let log = rec.take_coverage().expect("armed");
    let atlas = rf_nes::rebuild::build_atlas(
        rf_nes::NesRom::from_ines_bytes(&ines)
            .expect("rom")
            .prg_rom(),
        &log,
    );
    let f = atlas
        .functions
        .iter()
        .find(|f| f.entry_cpu == 0x8060)
        .expect("the NMI handler is an atlas function");
    let row = |name: &str, shape: u64| rf_rebuild::RecipeFunction {
        grade: rf_rebuild::Grade::Observed,
        entry: None,
        insn_count: None,
        mode: None,
        confidence: None,
        name: name.to_string(),
        shape_hash: shape,
        exact_hash: None,
        address_hint: None,
        hooks: rf_rebuild::HookPoints {
            entry: true,
            exit: false,
        },
        source: "test".to_string(),
    };
    let setup = |lua: &str| crate::rebuild::HookSetup {
        manifest: rf_plugin_sdk::Manifest {
            id: "core-thread-hooks".into(),
            version: "0.1.0".into(),
            api: "0.1".into(),
            license: "MIT".into(),
            provenance: "test".into(),
            capabilities: rf_plugin_sdk::Capabilities {
                function_hooks: true,
                ..rf_plugin_sdk::Capabilities::default()
            },
        },
        lua_source: lua.to_string(),
        recipe: rf_rebuild::Recipe {
            id: "t".into(),
            engine: "t".into(),
            functions: vec![row("nmi", f.shape_hash), row("ghost", 0x1234)],
            ram: vec![],
            patches: vec![],
            ..Default::default()
        },
    };

    let core = spawn(ines).expect("spawns a core thread");
    let send = |c| core.cmd_tx.send(c).expect("accepted");
    // Pulls frames until `done` accepts a message; every message is seen.
    let step_until = |max: usize, done: &mut dyn FnMut(&FrameMsg) -> bool| {
        for _ in 0..max {
            send(CoreCommand::StepFrame);
            let CoreEvent::Frame(msg) = core
                .evt_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("frame")
            else {
                continue;
            };
            // The UI's duty (see `app::pump_core_events`): give the slot
            // back, or the core thread drops every frame after the cap.
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            if done(&msg) {
                return true;
            }
        }
        false
    };
    send(CoreCommand::SetCoverage(true));
    // Like the Rebuild test above: the recording steps are not waited on
    // one by one (the boot frame can end without a message), but what
    // they produce is drained so the frame channel has room again.
    for _ in 0..40 {
        send(CoreCommand::StepFrame);
        while let Ok(CoreEvent::Frame(_)) = core.evt_rx.recv_timeout(Duration::from_millis(50)) {
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
        }
    }
    send(CoreCommand::SetCoverage(false));
    // Hooks are accepted before the atlas exists: nothing resolves yet.
    send(CoreCommand::SetHooks(Some(Box::new(setup(
        "rf.on_enter('nmi', function() end)\nrf.on_enter('ghost', function() end)",
    )))));
    send(CoreCommand::SetRebuild(true));
    let mut lines: Vec<String> = Vec::new();
    let seen = step_until(400, &mut |m| {
        if let Some(h) = &m.hooks {
            lines.clone_from(h);
        }
        lines.iter().any(|l| l.contains("active   nmi"))
    });
    assert!(seen, "the hook never resolved: {lines:?}");
    assert!(lines[0].contains("1 active, 1 inactive"), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("inactive ghost")),
        "an unmatched name is reported inactive: {lines:?}"
    );
    // And events are delivered once frames run with the atlas on.
    let fired = step_until(200, &mut |m| {
        if let Some(h) = &m.hooks {
            lines.clone_from(h);
        }
        lines
            .iter()
            .any(|l| l.contains("events delivered") && !l.contains("  0 events"))
    });
    assert!(fired, "no NMI event reached the hook: {lines:?}");

    // A script that does not load is reported, and drops the hooks.
    send(CoreCommand::SetHooks(Some(Box::new(setup(
        "this is not lua",
    )))));
    let mut error = None;
    step_until(50, &mut |m| {
        error = m.hooks.clone().filter(|h| h[0].contains("did not load"));
        error.is_some()
    });
    assert!(error.is_some(), "a load error must reach the panel");
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

/// The negative half: a core sitting Paused with no command must NOT
/// stream frames. Without this, "always send a frame every loop
/// iteration" would pass the two tests above while busy-spinning and
/// flooding the channel.
#[test]
fn a_paused_core_with_no_command_sends_no_frames() {
    let core = spawn(synthetic_nrom()).expect("synthetic NROM must spawn a core thread");
    // The core starts Paused (EmuStepper::from_ines_bytes).
    thread::sleep(Duration::from_millis(60));
    assert!(
        core.evt_rx.try_recv().is_err(),
        "a paused core must stay silent until commanded, not stream frames"
    );
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
}

#[test]
fn spawn_rejects_an_invalid_rom_synchronously_without_a_thread() {
    let result = spawn(vec![0u8; 4]);
    assert!(result.is_err(), "4 garbage bytes is not a valid iNES image");
    // Any NesLoadError is fine here; the point is this returns
    // synchronously rather than spawning a thread that immediately
    // crash-reports.
}

use rf_core_api::CoreSink as _;

/// A frame of `n` opaque pixels of `index`, rest background.
fn indexed_frame(w: usize, h: usize, spots: &[(usize, usize, u8)]) -> Vec<rf_core_api::PpuPixel> {
    let mut v = vec![
        rf_core_api::PpuPixel {
            palette_index: 0x0F,
            layer: rf_core_api::PixelLayer::Background(0),
            sprite_id: None,
            priority: 0,
        };
        w * h
    ];
    for &(x, y, idx) in spots {
        v[y * w + x] = rf_core_api::PpuPixel {
            palette_index: idx,
            layer: rf_core_api::PixelLayer::Sprite,
            sprite_id: Some(1),
            priority: 0,
        };
    }
    v
}

/// **Off costs exactly nothing.** Byte-for-byte the frame
/// `FrameBuffer` already composited — law 6's requirement, not an
/// optimisation, and the assertion that makes "opt-in" true rather
/// than merely claimed.
#[test]
fn display_rgba_is_the_untouched_frame_when_deflicker_is_off() {
    let mut historian = rf_enhance::sprite_historian::SpriteHistorian::new();
    let sink = rf_renderer::FrameBuffer::new();
    let mut builder =
        rf_core_api::FrameBundleBuilder::new(sink.width() as u16, sink.height() as u16);
    let bundle = builder.take(0);
    assert!(!historian.enabled(), "precondition: off by default");
    assert_eq!(
        display_rgba(&mut historian, &bundle, &sink, None),
        sink.to_vec(),
        "with de-flicker off the display frame must be the accuracy frame, unchanged"
    );
}

/// **The overlay survives the rebuild.** The bug this guards is
/// specific and silent: the dropped-sprite overlay is composited into
/// rgba inside `FrameBuffer`, while de-flicker reconstructs INDEXED
/// pixels — so rebuilding from indices throws the overlay away. A
/// user with both enhancements on would have watched one of them stop
/// working, with nothing on screen to say which or why.
#[test]
fn the_sprite_overlay_survives_a_deflicker_rebuild() {
    let mut historian = rf_enhance::sprite_historian::SpriteHistorian::new();
    historian.set_enabled(true);
    let sink = rf_renderer::FrameBuffer::new();
    let (w, h) = (sink.width(), sink.height());

    let mut builder =
        rf_core_api::FrameBundleBuilder::new(sink.width() as u16, sink.height() as u16);
    for y in 0..h {
        builder.video_scanline(y as u16, &indexed_frame(w, 1, &[])[..w]);
    }
    let bundle = builder.take(1);

    // One opaque overlay pixel, in a colour the background is not.
    let mut overlay = vec![
        rf_core_api::OverlayPixel {
            palette_index: 0,
            opaque: false,
        };
        w * h
    ];
    let (ox, oy) = (10usize, 20usize);
    overlay[oy * w + ox] = rf_core_api::OverlayPixel {
        palette_index: 0x16,
        opaque: true,
    };

    let rgba = display_rgba(&mut historian, &bundle, &sink, Some(&overlay));
    let want = rf_renderer::palette_index_to_rgb(0x16);
    let o = (oy * w + ox) * 4;
    assert_eq!(
        [rgba[o], rgba[o + 1], rgba[o + 2]],
        want,
        "the overlay pixel was erased by the de-flicker rebuild"
    );

    // And the guard against a vacuous version of the assertion above:
    // if the background happened to be the same colour, it would pass
    // with the overlay dropped.
    let bg = rf_renderer::palette_index_to_rgb(0x0F);
    assert_ne!(
        want, bg,
        "the overlay colour must differ from the background, or this test proves nothing"
    );
}

/// **`FrameBundle::video` is never perturbed.** The mode invariant in
/// its smallest form: the accuracy-exact frame the rest of the system
/// hashes must be identical before and after a reconstruction ran
/// over it. `SpriteHistorian::observe` takes `&[PpuPixel]` so this
/// cannot fail — which is exactly why it is worth pinning, since a
/// future signature change would be silent otherwise.
#[test]
fn deflicker_cannot_perturb_the_accuracy_frame() {
    let mut historian = rf_enhance::sprite_historian::SpriteHistorian::new();
    historian.set_enabled(true);
    let sink = rf_renderer::FrameBuffer::new();
    let w = sink.width();
    let mut builder =
        rf_core_api::FrameBundleBuilder::new(sink.width() as u16, sink.height() as u16);
    for y in 0..sink.height() {
        builder.video_scanline(y as u16, &indexed_frame(w, 1, &[(5, 0, 0x21)])[..w]);
    }
    let bundle = builder.take(2);
    let before = bundle.video.clone();
    let _ = display_rgba(&mut historian, &bundle, &sink, None);
    assert_eq!(
        bundle.video, before,
        "the accuracy-exact frame changed while an enhancement observed it"
    );
}

// ---- Ticket W2-22: NES save/load reproduces the next frame ---------

fn rf_scroller_rom() -> Option<Vec<u8>> {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/nes/rf-scroller/build/rf-scroller.nes");
    std::fs::read(fixture).ok()
}

fn fnv64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Receive the next frame, consuming it the way the UI does (W14-20's
/// back-pressure counter), or the core stops sending.
fn next_frame(core: &CoreHandle, wait: Duration) -> Option<Box<FrameMsg>> {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if let Ok(CoreEvent::Frame(m)) = core.evt_rx.recv_timeout(Duration::from_millis(200)) {
            core.pending_frames.fetch_sub(1, Ordering::AcqRel);
            return Some(m);
        }
    }
    None
}

/// Ticket W2-22: save at frame N, step, load that save, step again —
/// the two frames N+1 must be identical. Red before W2-22 on 1 of
/// these 5 probes (frame 171): the partly drawn scanline 0 was not
/// saved. Ported from branch ui/wave-17 under the same name.
#[test]
fn save_load_step_reproduces_the_next_frame() {
    let Some(rom) = rf_scroller_rom() else {
        eprintln!("SKIP: RF-Scroller fixture not built");
        return;
    };
    let dir = std::env::temp_dir().join(format!("rf_saveload_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let core = spawn(rom).unwrap();
    let mut mismatches = Vec::new();
    for start in [150u64, 157, 163, 170, 181] {
        loop {
            core.cmd_tx.send(CoreCommand::StepFrame).unwrap();
            let m = next_frame(&core, Duration::from_secs(5)).expect("frame");
            if m.frame_count >= start {
                break;
            }
        }
        core.cmd_tx
            .send(CoreCommand::SaveStateToSlot {
                dir: dir.clone(),
                stem: "slot1".into(),
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        core.cmd_tx.send(CoreCommand::StepFrame).unwrap();
        let first = next_frame(&core, Duration::from_secs(5)).expect("frame");
        let (container, _) = crate::state_slots::load(
            &dir,
            crate::state_slots::SlotId::Numbered(1),
            &crate::save_state::nes_migrations(),
        )
        .unwrap();
        core.cmd_tx
            .send(CoreCommand::ApplyState(Box::new(container)))
            .unwrap();
        core.cmd_tx.send(CoreCommand::StepFrame).unwrap();
        let again = next_frame(&core, Duration::from_secs(5)).expect("frame");
        if fnv64(&first.rgba) != fnv64(&again.rgba) {
            mismatches.push(first.frame_count);
        }
    }
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        mismatches.is_empty(),
        "frames not reproduced after save/load: {mismatches:?}"
    );
}

/// Run `rom` for 90 frames with `SetInterpolation(on)`: `(frame count, pixel hash, layers)` of each.
fn interpolation_run(
    rom: &[u8],
    on: bool,
) -> Vec<(u64, u64, Option<Box<crate::frame_interp::Captured>>)> {
    let core = spawn(rom.to_vec()).unwrap();
    core.cmd_tx.send(CoreCommand::SetInterpolation(on)).unwrap();
    core.cmd_tx.send(CoreCommand::Resume).unwrap();
    let mut frames = Vec::new();
    while frames.len() < 90 {
        let Some(m) = next_frame(&core, Duration::from_secs(5)) else {
            break;
        };
        frames.push((m.frame_count, fnv64(&m.rgba), m.interp));
    }
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
    frames
}

/// The mode-invariance claim of ticket W36-07/W37-06, shared by both consoles: the frames the thread
/// sends are byte-identical with interpolation on and off (the delay is the UI's), the layers ride on
/// the frames only when it is on.
fn assert_interpolation_adds_only_layers(rom: &[u8]) {
    let (off, on) = (interpolation_run(rom, false), interpolation_run(rom, true));
    assert!(
        off.len() >= 60 && on.len() >= 60,
        "frames arrived: {} / {}",
        off.len(),
        on.len()
    );
    assert!(off.iter().all(|f| f.2.is_none()), "no layers with it off");
    let with_layers = on.iter().filter(|f| f.2.is_some()).count();
    assert!(
        with_layers * 2 > on.len(),
        "layers ride on most frames: {with_layers}/{}",
        on.len()
    );
    let off_by_count: std::collections::HashMap<u64, u64> =
        off.iter().map(|f| (f.0, f.1)).collect();
    let common: Vec<_> = on
        .iter()
        .filter(|f| off_by_count.contains_key(&f.0))
        .collect();
    assert!(common.len() >= 30, "frames in both runs: {}", common.len());
    for f in &common {
        assert_eq!(
            off_by_count[&f.0], f.1,
            "frame {} identical with interpolation on",
            f.0
        );
    }
}

/// Ticket W36-07, mode-invariant at the core thread, NES.
#[test]
fn interpolation_changes_no_frame_the_core_sends_and_only_adds_layers() {
    let Some(rom) = rf_scroller_rom() else {
        eprintln!("SKIP: RF-Scroller fixture not built");
        return;
    };
    assert_interpolation_adds_only_layers(&rom);
    // And the layers are the NES's.
    let on = interpolation_run(&rom, true);
    assert!(on
        .iter()
        .filter_map(|f| f.2.as_deref())
        .all(|c| matches!(c, crate::frame_interp::Captured::Nes(_))));
}

/// Ticket W37-06, mode-invariant at the core thread, SNES: capturing every dot's layer and every
/// row's registers changes no frame the core sends, and the layers are the SNES's.
#[test]
fn snes_interpolation_changes_no_frame_the_core_sends_and_only_adds_layers() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/snes/rf-scroller-s/build/rf-scroller-s.sfc");
    let Ok(rom) = std::fs::read(fixture) else {
        eprintln!("SKIP: RF-Scroller-S fixture not built");
        return;
    };
    assert_interpolation_adds_only_layers(&rom);
    let on = interpolation_run(&rom, true);
    assert!(on
        .iter()
        .filter_map(|f| f.2.as_deref())
        .all(|c| matches!(c, crate::frame_interp::Captured::Snes(_))));
}

/// Ticket W44-06: the 3D scene fills the sky behind the hills in the colour the picture shows there,
/// at 4:3 too. A game may paint it with the fixed colour over a black backdrop, so only the lines'
/// registers say which it is, and those used to come with widescreen alone.
#[test]
fn the_scene_hears_the_skys_colour_without_widescreen() {
    let mut rom = synthetic_lorom();
    let program = [
        0xA9, 0x20, 0x8D, 0x31, 0x21, // colour math on the backdrop
        0xA9, 0x9F, 0x8D, 0x32, 0x21, // adds the fixed colour: blue
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // screen on
        0x80, 0xFE, // and stay
    ];
    rom[..program.len()].copy_from_slice(&program);
    let core = spawn(rom).unwrap();
    for command in [
        CoreCommand::SetTileGridCapture(true),
        CoreCommand::SetSceneFacts(Some(Box::default())),
    ] {
        core.cmd_tx.send(command).unwrap();
    }
    let mut last = None;
    for _ in 0..4 {
        core.cmd_tx.send(CoreCommand::StepFrame).unwrap();
        last = next_frame(&core, Duration::from_secs(30));
    }
    let _ = core.cmd_tx.send(CoreCommand::Shutdown);
    let _ = core.join_handle.join();
    let last = last.expect("a frame");
    assert_eq!(last.width, 256);
    let shown = [0, 1, 2].map(|c| last.rgba[(100 * 256 + 128) * 4 + c]);
    assert_eq!(shown, [0, 0, 255], "the picture is blue");
    assert_eq!(last.backdrop_rows[100], Some(shown));
}
