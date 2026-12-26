use apus_js::{JsEngine, ManualClock};
use apus_runtime::UiTree;
use std::time::Duration;

const LIST: &str = r#"
    import { mount, VirtualFor, View, Text, onCleanup } from '@apus/runtime';
    let live = 0, ticks = 0, clicks = 0;
    globalThis.stopList = mount(() => VirtualFor({
        each: Array.from({length: 10010}, (_, i) => i),
        itemHeight: 20, viewportHeight: 200, overscan: 2,
        children(item) {
            live++;
            let disposed = false;
            const timer = setInterval(() => {
                if (disposed) throw Error('disposed timer ' + item());
                ticks++;
            }, 100);
            onCleanup(() => {
                if (disposed) throw Error('double cleanup ' + item());
                disposed = true;
                clearInterval(timer);
                live--;
            });
            return View({
                style: {height: 20},
                onClick(expected) {
                    if (disposed || live !== Number(expected) || ticks !== live)
                        throw Error(JSON.stringify({disposed, live, ticks, expected}));
                    ticks = 0;
                    clicks++;
                },
                children: Text({children: String(item())})
            });
        }
    }));
    globalThis.checkReleased = expected => {
        if (live || ticks || clicks !== expected) throw Error(JSON.stringify({live, ticks, clicks, expected}));
    };
"#;

fn scroll_pages(step: usize, rounds: usize) {
    let clock = ManualClock::default();
    let mut engine = JsEngine::with_manual_clock(clock.clone()).unwrap();
    let mut tree = UiTree::new();
    engine.eval_module("list.js", LIST, &mut tree).unwrap();
    let root = tree.root().unwrap();
    let pages = (0..=1000).step_by(step).chain((0..1000).step_by(step).rev());
    let mut previous = 0;
    let mut stale = None;
    let mut samples = 0;
    for page in std::iter::once(0).chain((0..rounds).flat_map(|_| pages.clone().skip(1))) {
        if page != previous {
            assert!(tree.dispatch_wheel(10., 10., (page as f32 - previous as f32) * 200.));
        }
        previous = page;
        assert!(!engine.advance_layout(&mut tree, 320., 200.).unwrap());
        assert_eq!(tree.scroll_y(root), page as f32 * 200.);
        let first: usize = page * 10;
        let range = first.saturating_sub(2)..(first + 12).min(10010);
        let rows = range.len();
        // Scroll container and spacer, then a View and Text for each mounted row.
        assert_eq!(tree.node_count(), 2 + 2 * rows, "page {page}");
        assert_eq!(tree.all_measures().len(), tree.node_count());
        let nodes = tree.snapshot_tree();
        let labels = nodes.iter().filter_map(|n| n.text.as_deref()).map(|s| s.parse::<usize>().unwrap());
        assert!(labels.eq(range), "page {page}");
        assert_eq!(nodes.iter().map(|n| n.events.len()).sum::<usize>(), rows + 2);

        clock.advance(Duration::from_millis(100));
        engine.poll_timers(&mut tree).unwrap();
        if let Some(handler) = stale {
            engine.dispatch_handler(handler, &mut tree).unwrap();
        }
        let (_, handler) = tree.dispatch_click(10., 100.).unwrap();
        engine.dispatch_handler_arg(handler, Some(&rows.to_string()), &mut tree).unwrap();
        // The middle row leaves the overscan window on the next page.
        stale = Some(handler);
        samples += 1;
    }
    engine.eval_module("stop.js", "stopList()", &mut tree).unwrap();
    assert_eq!(tree.root(), None);
    assert_eq!(tree.node_count(), 0);
    assert!(!tree.has_pending_observers());
    assert_eq!(engine.next_timer_delay(), None);
    engine.dispatch_handler(stale.unwrap(), &mut tree).unwrap();
    engine.eval_module("verify.js", &format!("checkReleased({samples})"), &mut tree).unwrap();
}

#[test]
fn jump_through_long_list() {
    scroll_pages(50, 1);
}

#[test]
#[ignore = "scroll through every page in both directions"]
fn scroll_through_long_list() {
    let rounds = std::env::var("APUS_LIST_ROUNDS").map_or(1, |value| value.parse().unwrap());
    assert!(rounds > 0);
    scroll_pages(1, rounds);
}
