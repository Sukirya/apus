use apus_js::JsEngine;
use apus_runtime::UiTree;

fn compile_chat(path: &str) -> (JsEngine, UiTree) {
    let output = std::process::Command::new("node")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .args(["packages/apus-compiler/src/cli.mjs", path])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine.eval_module("chat.js", std::str::from_utf8(&output.stdout).unwrap(), &mut tree).unwrap();
    (engine, tree)
}

#[test]
fn preview_delegation_and_paged_table_updates() {
    let (mut engine, mut tree) = compile_chat("crates/apus-js/tests/chat-extension.tsx");
    let lookup = |tree: &UiTree, text: &str| {
        tree.snapshot_tree().into_iter().find(|n| n.text.as_deref() == Some(text)).map(|n| n.id)
    };
    let header = lookup(&tree, "Name").unwrap();
    assert!(lookup(&tree, "<b>literal</b>").is_some());
    assert!(lookup(&tree, "<p>source</p>").is_some());
    engine.eval_module("update.js", "replacePreview()", &mut tree).unwrap();
    assert_eq!(lookup(&tree, "Name"), Some(header));
    assert!(lookup(&tree, "new").is_some());
    assert!(lookup(&tree, "<p>source</p>").is_none());
    assert!(lookup(&tree, "preview updated").is_some());
    engine.eval_module("close.js", "closePreview()", &mut tree).unwrap();
    engine.eval_module("check.js", "checkCleanup()", &mut tree).unwrap();
    assert!(lookup(&tree, "preview updated").is_none());
}

#[test]
fn compiled_chat_stream_keeps_completed_native_nodes() {
    let (mut engine, mut tree) = compile_chat("examples/rich-chat.tsx");
    engine.advance_layout(&mut tree, 560., 480.).unwrap();
    let lookup = |tree: &UiTree, text: &str| {
        tree.snapshot_tree().into_iter().find(|n| n.text.as_deref() == Some(text)).map(|n| n.id)
    };
    let stable = ["Assistant", "Review response", "Copy"].map(|s| (s, lookup(&tree, s).unwrap()));
    assert_eq!(lookup(&tree, "Tokens"), None);
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!(engine.poll_timers(&mut tree).unwrap());
    engine.advance_layout(&mut tree, 560., 480.).unwrap();
    assert!(lookup(&tree, "Tokens").is_some());
    for (text, id) in stable {
        assert_eq!(tree.node_text(id), Some(text));
    }
}

#[test]
fn streaming_tail_respects_manual_scroll_and_measured_heights() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine.eval_module("history.js", r#"
        import {VirtualFor, mount, Text, signal} from '@apus/runtime';
        const tail = signal(20);
        globalThis.grow = () => tail.update(h => h+40);
        mount(() => VirtualFor({
            each:Array.from({length:5000},(_,i)=>i), itemHeight:20, viewportHeight:100,
            measureItems:true, scrollStick:'bottom', overscan:2,
            children:item=>Text({get style(){return {height:item()===4999 ? tail() : 20}},get children(){return item()}})
        }));
    "#,&mut tree).unwrap();
    let root = tree.root().unwrap();
    assert!(!engine.advance_layout(&mut tree, 320., 100.).unwrap());
    assert!(tree.node_count() < 30);
    assert_eq!(tree.scroll_y(root), 99900.);
    engine.eval_module("append.js", "grow()", &mut tree).unwrap();
    assert!(!engine.advance_layout(&mut tree, 320., 100.).unwrap());
    assert_eq!(tree.scroll_y(root), 99940.);
    assert!(tree.dispatch_wheel(20., 20., -60.));
    engine.advance_layout(&mut tree, 320., 100.).unwrap();
    let manual = tree.scroll_y(root);
    assert_eq!(manual, 99880.);
    engine.eval_module("append2.js", "grow()", &mut tree).unwrap();
    assert!(!engine.advance_layout(&mut tree, 320., 100.).unwrap());
    assert_eq!(tree.scroll_y(root), manual);
}
