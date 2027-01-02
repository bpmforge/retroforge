//! W44-07: a side-view scene through the temporal upscaler while the level
//! scrolls. The level moves inside its textures, never the mesh, so without
//! [`before`] the upscaler believes that nothing moves and smears it.

use rf_renderer::diorama::{camera_matrices, DioramaCamera, DioramaPass, WINDOW_FOV_Y_DEG};
use rf_renderer::diorama_gbuffer::read_motion;
use rf_renderer::diorama_mesh::Vertex;
use rf_renderer::diorama_side::{
    before, build_vertices_side, Atlas, BackPlane, Moved, SideBillboard, SideScene, Stage,
};
use rf_renderer::gpu::GpuContext;
use rf_renderer::hd2d_temporal::{Hd2dTemporal, MeshFrame};
use rf_renderer::temporal::TemporalBackend;

const W: u32 = 160;
const H: u32 = 90;
const PITCH: u32 = H + 2;
const SLOTS: u32 = 3;
const INTERNAL: (u32, u32) = (640, 360);
const OUTPUT: (u32, u32) = (1280, 720);
/// How far the level and the hills behind it go by per frame.
const SPEED: [i64; 2] = [3, 1];

fn gpu_or_skip(name: &str) -> Option<GpuContext> {
    match GpuContext::request_headless() {
        Ok(g) => Some(g),
        Err(e) => {
            if std::env::var_os("CI").is_some() {
                panic!("{name} cannot skip in CI: {e}");
            }
            eprintln!("SKIP {name}: no wgpu adapter ({e})");
            None
        }
    }
}

/// A colour for the 4 x 4 block at a place in the world.
fn block(x: i64, y: i64, salt: i64) -> [u8; 4] {
    let n = (x.div_euclid(4) * 7919 + y.div_euclid(4) * 104_729 + salt * 1_299_709).unsigned_abs();
    let n = n.wrapping_mul(2_654_435_761) >> 7;
    [
        60 + (n % 160) as u8,
        60 + (n / 160 % 160) as u8,
        60 + (n / 25_600 % 160) as u8,
        255,
    ]
}

/// Ground below row 45 (slot 0), hills below row 20 (slot 1), sky (slot 2).
fn atlas(frame: i64) -> Vec<u8> {
    let mut out = vec![0u8; (W * PITCH * SLOTS * 4) as usize];
    let mut put = |slot: u32, x: u32, y: u32, c: [u8; 4]| {
        let at = (((slot * PITCH + y) * W + x) * 4) as usize;
        out[at..at + 4].copy_from_slice(&c);
    };
    for y in 0..H {
        for x in 0..W {
            let (wx, wy) = (i64::from(x), i64::from(y));
            if y >= 45 {
                put(0, x, y, block(wx + frame * SPEED[0], wy, 1));
            }
            if y >= 20 {
                put(1, x, y, block(wx + frame * SPEED[1], wy, 2));
            }
            put(2, x, y, [90, 150, 230, 255]);
        }
    }
    out
}

struct Shot {
    vertices: Vec<Vertex>,
    before: Vec<Vertex>,
    vp: camera_matrices::Mat4,
}

/// The mesh of every frame, and where last frame had what it shows: `slots`
/// and `figures` say how far those moved.
fn shot(slots: &[[f32; 2]], figures: &[[f32; 2]], billboards: &[SideBillboard]) -> Shot {
    let (w, h) = (W as f32, H as f32);
    let (cols, rows) = (W / 10, H / 10);
    // The ground's rows are blocks.
    let depth: Vec<u8> = (0..rows * cols)
        .map(|i| if i / cols >= 5 { 8 } else { 0 })
        .collect();
    let slope = vec![0i8; depth.len()];
    let camera = DioramaCamera {
        pitch_deg: 40.0,
        ..DioramaCamera::default()
    };
    let (aspect, target) = (w / h, (w / 2.0, h / 2.0));
    let place = camera_matrices::side_placement(w, h, aspect, WINDOW_FOV_Y_DEG, &camera, target);
    let plane = |slot, back_px| BackPlane {
        slot,
        back_px,
        ..BackPlane::default()
    };
    let scene = SideScene {
        plane_w: w,
        plane_h: h,
        origin: [0.0, 0.0],
        tile_px: 10.0,
        cols,
        rows,
        depth: &depth,
        slope: &slope,
        billboards,
        back_px: 0.0,
        atlas: Atlas {
            slots: SLOTS,
            pitch_px: PITCH as f32,
            playfield: 0,
        },
        back_planes: &[plane(1, 24.0), plane(2, 60.0)],
        ref_eye: [target.0, target.1, place.distance],
        overscan_px: 0.0,
        stage: Stage::default(),
    };
    let vertices = build_vertices_side(&scene, place.eye);
    let moved = Moved {
        slots,
        billboards: figures,
        ref_eye: scene.ref_eye,
    };
    Shot {
        before: before(&scene, &vertices, &moved),
        vertices,
        vp: camera_matrices::view_proj_side(w, h, aspect, WINDOW_FOV_Y_DEG, &camera, target),
    }
}

/// How the level goes by, in the form [`before`] wants it.
fn scrolling() -> [[f32; 2]; 3] {
    [
        [-(SPEED[0] as f32), 0.0],
        [-(SPEED[1] as f32), 0.0],
        [0.0, 0.0],
    ]
}

fn mean_difference(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(p, q)| u64::from(p.abs_diff(*q)))
        .sum();
    sum as f64 / a.len() as f64
}

/// What the upscaler is given each frame.
#[derive(Clone, Copy, PartialEq)]
enum Given {
    Motion,
    NoMotion,
    /// The motion, and no frame before this one.
    Fresh,
}

/// The last of 24 scrolling frames as the upscaler leaves it, one picture per
/// [`Given`], and its motion picture.
fn run(gpu: &GpuContext, metalfx: bool) -> ([Vec<u8>; 3], Vec<[f32; 2]>, TemporalBackend) {
    const FRAMES: i64 = 24;
    let pass = DioramaPass::new(gpu);
    let shot = shot(&scrolling(), &[], &[]);
    let (mut motion, mut backend) = (Vec::new(), TemporalBackend::Portable);
    let pictures = [Given::Motion, Given::NoMotion, Given::Fresh].map(|given| {
        let mut up = Hd2dTemporal::new(gpu, INTERNAL, OUTPUT, metalfx);
        backend = up.backend();
        for frame in 0..FRAMES {
            if given == Given::Fresh {
                up.reset();
            }
            let mesh = MeshFrame {
                vertices: &shot.vertices,
                before: (given != Given::NoMotion).then_some(shot.before.as_slice()),
                ground_rgba: &atlas(frame),
                ground_size: (W, PITCH * SLOTS),
                sprite_rgba: &[0; 4],
                sprite_size: (1, 1),
                vp: shot.vp,
            };
            up.render_mesh(gpu, &pass, None, &mesh).expect("a frame");
        }
        if given == Given::Motion {
            let images = up.last_gbuffer().expect("drawn");
            motion = read_motion(gpu, &images.motion, INTERNAL).expect("motion");
        }
        up.upscaler().read_output(gpu).expect("a picture")
    });
    (pictures, motion, backend)
}

/// The same frame drawn at the full size.
fn native(gpu: &GpuContext) -> Vec<u8> {
    let shot = shot(&[], &[], &[]);
    DioramaPass::new(gpu)
        .render_with_vp(
            gpu,
            &shot.vertices,
            &atlas(23),
            W,
            PITCH * SLOTS,
            &[0; 4],
            1,
            1,
            shot.vp,
            OUTPUT.0,
            OUTPUT.1,
        )
        .expect("renders")
}

fn check(gpu: &GpuContext, metalfx: bool) {
    let (pictures, motion, backend) = run(gpu, metalfx);
    let want = native(gpu);
    let [good, bad, fresh] = pictures.map(|p| mean_difference(&p, &want));
    println!("{backend:?}: {good:.2} with the motion, {bad:.2} without, {fresh:.2} fresh");
    // MetalFX drops a history that does not fit; the portable one smears it.
    let gain = match backend {
        TemporalBackend::Portable => 0.6,
        TemporalBackend::MetalFx => 0.98,
    };
    assert!(good < bad * gain, "{good} with the motion, {bad} without");
    assert!(good < fresh * 1.05, "the history smears: {good}, {fresh}");

    // What goes by: the vector points to where it was, further right. One dot
    // is four pixels here, a little more on the blocks that come forward.
    let at = |x: u32, y: u32| motion[(y * INTERNAL.0 + x) as usize];
    let (ground, hills, sky) = (at(320, 300), at(320, 130), at(320, 20));
    println!("ground {ground:?}, hills {hills:?}, sky {sky:?}");
    let px = INTERNAL.0 as f32 / W as f32;
    let dots = |m: [f32; 2]| m[0] / px;
    assert!((dots(ground) - 3.0).abs() < 0.5, "ground {}", dots(ground));
    assert!((dots(hills) - 1.0).abs() < 0.2, "hills {}", dots(hills));
    assert!(sky[0].abs() < 0.01 && ground[1].abs() < 0.1, "{sky:?}");
}

#[test]
fn a_scrolling_level_stays_sharp_through_the_portable_upscaler() {
    let Some(gpu) = gpu_or_skip("a_scrolling_level_stays_sharp") else {
        return;
    };
    check(&gpu, false);
}

/// With MetalFX where this build and this Mac have it, else the same again.
#[test]
fn a_scrolling_level_stays_sharp_through_the_preferred_upscaler() {
    let Some(gpu) = gpu_or_skip("a_scrolling_level_stays_sharp, preferred") else {
        return;
    };
    check(&gpu, true);
}

#[test]
fn a_figure_has_its_own_motion() {
    let figure = |x: f32| SideBillboard {
        center_x_px: x,
        feet_y_px: 50.0,
        width_px: 16.0,
        height_px: 16.0,
        uv: [x / 160.0, 0.4, (x + 16.0) / 160.0, 0.6],
        behind_bg: false,
    };
    let shot = shot(
        &scrolling(),
        &[[0.0, 2.0], [5.0, 0.0]],
        &[figure(40.0), figure(100.0)],
    );
    let quads = shot.vertices.chunks(6).zip(shot.before.chunks(6));
    let moved: Vec<[f32; 2]> = quads
        .filter(|(now, _)| now[0].kind == rf_renderer::diorama_mesh::kind::SPRITE)
        .map(|(now, was)| [now[0].pos[0] - was[0].pos[0], was[0].pos[1] - now[0].pos[1]])
        .collect();
    assert_eq!(moved, [[0.0, 2.0], [5.0, 0.0]], "right and down");
}

/// A camera that follows the player moves the point the far planes are scaled
/// about, and zooming changes how much: from where a plane stands now, `before`
/// finds where it stood.
#[test]
fn a_far_plane_is_followed_through_a_moving_camera() {
    let mesh = |x: f32, ref_eye: [f32; 3]| {
        let scene = SideScene {
            plane_w: 100.0,
            plane_h: 50.0,
            origin: [0.0, 0.0],
            tile_px: 10.0,
            cols: 0,
            rows: 0,
            depth: &[],
            slope: &[],
            billboards: &[],
            back_px: 0.0,
            atlas: Atlas {
                slots: 2,
                pitch_px: 50.0,
                playfield: 0,
            },
            back_planes: &[BackPlane {
                slot: 1,
                back_px: 40.0,
                ..BackPlane::default()
            }],
            ref_eye,
            overscan_px: 0.0,
            stage: Stage::default(),
        };
        let vertices = build_vertices_side(&scene, [50.0, 25.0, 100.0]);
        let moved = Moved {
            slots: &[[0.0; 2], [x, 0.0]],
            billboards: &[],
            ref_eye: [50.0, 25.0, 100.0],
        };
        (before(&scene, &vertices, &moved), vertices)
    };
    let (_, then) = mesh(0.0, [50.0, 25.0, 100.0]);
    let (was, _) = mesh(0.0, [58.0, 20.0, 80.0]);
    let (scrolled, _) = mesh(3.0, [58.0, 20.0, 80.0]);
    for ((a, b), c) in then.iter().zip(&was).zip(&scrolled) {
        for i in 0..3 {
            assert!((a.pos[i] - b.pos[i]).abs() < 1e-3, "{a:?} {b:?}");
        }
        // Three dots further left on a plane drawn 1.4 times its size, unless
        // this is the playfield's own.
        let far = if a.pos[2] < -1.0 { 3.0 * 1.4 } else { 0.0 };
        assert!((a.pos[0] - c.pos[0] - far).abs() < 1e-3, "{a:?} {c:?}");
    }
}
