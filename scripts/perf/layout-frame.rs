use apus_app::CLEAR_COLOR;
use apus_gpu::Rect;
use apus_js::JsEngine;
use apus_render::{diff_display_list, DirtyRegion, Framebuffer, PixelFormat, SoftwareRenderer};
use apus_runtime::UiTree;
use std::time::Instant;

const SCENE: &str = r#"
import { View, Text, mount, signal } from '@apus/runtime';
const changed = signal(INITIAL);
mount(() => View({
  style: 'flex-direction: column; width: 1440px; height: 960px',
  onClick: () => changed.update(x => !x),
  children: Array.from({length: 40}, (_, row) => View({
    style: 'flex-direction: row; width: 1440px; height: 24px',
    children: Array.from({length: 12}, (_, col) => View({
      style: 'width: 120px; height: 24px',
      children: Text({get children() {
        return row === 20 && col === 6 ? (changed() ? 'Updated 88' : 'Idle') : 'Cell ' + (12*row+col);
      }})
    }))
  }))
}));
"#;

fn mount(initial: bool) -> (JsEngine, UiTree) {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine.eval_module("grid.js", &SCENE.replace("INITIAL", &initial.to_string()), &mut tree).unwrap();
    assert!(!engine.advance_layout(&mut tree, 1440., 960.).unwrap());
    assert_eq!(tree.node_count(), 1001);
    (engine, tree)
}

fn surface() -> Framebuffer {
    Framebuffer::with_format(1440, 960, 1., PixelFormat::Bgra)
}

fn main() {
    let viewport = Rect { x: 0., y: 0., w: 1440., h: 960. };
    let refs = [false, true].map(|initial| {
        let (_engine, tree) = mount(initial);
        let mut fb = surface();
        let list = tree.build_display_list(CLEAR_COLOR);
        assert!(list.len() >= 480);
        SoftwareRenderer::new().submit_clipped(&mut fb, &list, None).unwrap();
        (tree.all_measures(), fb.pixels, list.len())
    });
    assert_ne!(refs[0].1 == refs[1].1, true);
    let (mut engine, mut tree) = mount(false);
    let target = tree.snapshot_tree().into_iter().find(|n| n.text.as_deref() == Some("Idle")).unwrap();
    let rect = tree.node_rect(target.parent.unwrap()).unwrap();
    assert_eq!((rect.x, rect.y, rect.w, rect.h), (720., 480., 120., 24.));
    let mut renderer = SoftwareRenderer::new();
    let mut fb = surface();
    let mut prev = tree.build_display_list(CLEAR_COLOR);
    renderer.submit_clipped(&mut fb, &prev, None).unwrap();
    let mut samples = Vec::new();
    for i in 1..=121 {
        let start = Instant::now();
        apus_app::dispatch_press(&mut engine, &mut tree, 730., 490.).unwrap();
        let event = Instant::now();
        assert!(!engine.advance_layout(&mut tree, 1440., 960.).unwrap());
        let layout = Instant::now();
        let cmds = tree.build_display_list(CLEAR_COLOR);
        let clip = match diff_display_list(&prev, &cmds, viewport) {
            DirtyRegion::Rect(r) => Some(r),
            DirtyRegion::Full => None,
            DirtyRegion::None => panic!("missing text damage"),
        };
        let diff = Instant::now();
        renderer.submit_clipped(&mut fb, &cmds, clip).unwrap();
        prev = cmds;
        let end = Instant::now();
        let state = i % 2;
        let (geometry, pixels, count) = &refs[state];
        assert_eq!(tree.node_text(target.id), Some(["Idle", "Updated 88"][state]));
        assert_eq!(prev.len(), *count);
        assert!(tree.all_measures() == *geometry, "frame {i} geometry");
        assert!(fb.pixels == *pixels, "frame {i} pixels");
        if i > 20 {
            samples.push([event - start, layout - event, diff - layout, end - diff, end - start].map(|d| d.as_nanos()));
        }
    }
    for (_, pixels, count) in refs {
        let checksum = pixels.iter().fold(0u64, |value, byte| value.wrapping_mul(31).wrapping_add(*byte as u64));
        println!("reference {count} {checksum}");
    }
    for sample in samples {
        println!("{sample:?}");
    }
}
