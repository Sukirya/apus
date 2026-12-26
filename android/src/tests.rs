use super::*;

#[test]
#[ignore = "requires the packaged demo bundle produced by build.ps1"]
fn packaged_demo_counter() {
    let source = std::fs::read_to_string("target/package/assets/main.js").unwrap();
    let mut app = App::new(&source).unwrap();
    let size = PhysicalSize { width: 720, height: 1280 };
    let scale = ScaleFactor(2.);
    app.draw(size, scale).unwrap();
    let frame = app.frame.as_ref().unwrap();
    let rows = frame.pixels.chunks_exact(frame.width as usize * 4);
    let button: Vec<_> = rows
        .enumerate()
        .filter(|(_, row)| [240usize, 480].iter().all(|&x| row[x * 4..x * 4 + 4] == [114, 222, 193, 255]))
        .map(|(y, _)| y)
        .collect();
    assert!(!button.is_empty(), "Add one is not visible");
    app.tap(360., button[button.len() / 2] as f32).unwrap();
    assert!(app.draw(size, scale).unwrap().1);
    assert!(app.tree.snapshot_tree().iter().any(|node| node.text.as_deref() == Some("1")));
    let after = app.frame.as_ref().unwrap().pixels.clone();
    app.pause();
    app.draw(size, scale).unwrap();
    assert!(app.frame.as_ref().unwrap().pixels == after);
}

#[test]
fn failed_desktop_reply_does_not_drop_later_replies() {
    let mut app = App::new(
        r##"
        import { View, desktop, mount, signal } from "@apus/runtime";
        const color = signal("#000000"), width = signal(100);
        mount(() => View({get style(){return {background:color(),width:width()}}}));
        desktop.clientSize().then(() => width.set("bad"));
        desktop.clientSize().then(() => color.set("#123456"));"##,
    )
    .unwrap();
    let size = PhysicalSize { width: 100, height: 100 };
    assert_eq!(app.draw(size, ScaleFactor(1.)).unwrap(), (None, true));
    assert_eq!(&app.frame.as_ref().unwrap().pixels[..4], &[18, 52, 86, 255]);
}

#[test]
fn failed_observer_still_presents_successful_updates() {
    let mut app = App::new(
        r##"
        import { View, mount, signal } from "@apus/runtime";
        const color = signal("#000000");
        mount(() => View({get style(){return "background: " + color()},children:[
            View({style:"height: 20px",onResize(){throw Error("failed")}}),
            View({style:"height: 20px",onResize(){color.set("#123456")}})
        ]}));"##,
    )
    .unwrap();
    let size = PhysicalSize { width: 100, height: 100 };
    assert_eq!(app.draw(size, ScaleFactor(1.)).unwrap(), (None, true));
    assert_eq!(&app.frame.as_ref().unwrap().pixels[..4], &[18, 52, 86, 255]);
}

#[test]
fn failed_timer_still_presents_successful_updates() {
    let mut app = App::new(
        r##"
        import { View, mount, signal } from "@apus/runtime";
        const color = signal("#000000");
        mount(() => View({get style(){return "background: " + color()}}));
        setTimeout(() => { throw Error("failed"); });
        setTimeout(() => color.set("#123456"));"##,
    )
    .unwrap();
    let size = PhysicalSize { width: 100, height: 100 };
    assert_eq!(app.draw(size, ScaleFactor(1.)).unwrap(), (None, true));
    assert_eq!(&app.frame.as_ref().unwrap().pixels[..4], &[18, 52, 86, 255]);
}

#[test]
fn tap_at_double_density_survives_surface_loss() {
    let mut app = App::new(
        r##"
        import { View, Text, mount, signal } from "@apus/runtime";
        const count = signal(0);
        mount(() => View({style:"padding: 30px; background: #123456",children:[
            View({style:"width: 60px; height: 30px",onClick:()=>count.update(n=>n+1),
                children:[Text({get children(){return String(count())}})]})
        ]}));"##,
    )
    .unwrap();
    let size = PhysicalSize { width: 400, height: 240 };
    assert_eq!(app.draw(size, ScaleFactor(2.0)).unwrap(), (None, true));
    assert_eq!(app.draw(size, ScaleFactor(2.0)).unwrap(), (None, false));
    assert_eq!(&app.frame.as_ref().unwrap().pixels[..4], &[18, 52, 86, 255]);
    app.tap(120., 90.).unwrap();
    app.pause();
    assert!(app.frame.is_none());
    app.draw(PhysicalSize { width: 240, height: 400 }, ScaleFactor(1.0)).unwrap();
    assert_eq!(app.tree.snapshot_tree().into_iter().find_map(|n| n.text).as_deref(), Some("1"));
}

#[test]
fn input_commits_once_and_backspace_removes_a_character() {
    let mut app = App::new(
        r#"
        import { Input, mount } from "@apus/runtime";
        mount(() => Input({style:"height: 40px"}));"#,
    )
    .unwrap();
    app.draw(PhysicalSize { width: 240, height: 120 }, ScaleFactor(1.)).unwrap();
    assert!(app.tap(10., 10.).unwrap());
    app.edit(0, "ni").unwrap();
    app.edit(1, "你a").unwrap();
    app.edit(2, "").unwrap();
    let input = app.tree.node_snapshot(app.tree.focused().unwrap()).unwrap();
    assert_eq!(input.text.as_deref(), Some("你"));
}

#[test]
fn scroll_and_cancelled_tap() {
    let mut app = App::new(
        r#"
        import { ScrollView, View, mount } from "@apus/runtime";
        mount(() => ScrollView({children:[View({style:"height: 400px",
            onPointerDown:e=>e.preventDefault(), onClick:()=>{throw Error("cancelled")}
        })]}));"#,
    )
    .unwrap();
    app.draw(PhysicalSize { width: 240, height: 240 }, ScaleFactor(2.)).unwrap();
    app.tap(20., 20.).unwrap();
    app.scroll(20., 20., 80.);
    assert!(app.tree.snapshot_tree().iter().any(|n| n.scroll_y == 40.));
}
