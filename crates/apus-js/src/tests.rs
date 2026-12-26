use super::*;
use apus_runtime::NodeId;

#[test]
fn interrupt_stops_synchronous_loops_and_allows_a_fresh_mount() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    let error = engine.eval_module("loop", "while (true) {}", &mut tree).unwrap_err();
    assert!(error.to_string().contains("budget"));
    assert!(engine.is_exhausted());
    assert_eq!(engine.next_timer_delay(), None);
    engine
        .reload_module("valid", "import {mount,Text} from '@apus/runtime'; mount(()=>Text({children:'ok'}))", &mut tree)
        .unwrap();
    assert!(!engine.is_exhausted());
    assert_eq!(tree.node_text(tree.root().unwrap()), Some("ok"));
}

#[test]
fn reload_replaces_only_exhausted_engines_after_successful_evaluation() {
    let clock = ManualClock::default();
    let mut engine = JsEngine::with_manual_clock(clock.clone()).unwrap();
    let wake: WakeFn = Arc::new(|| {});
    engine.set_waker(wake.clone());
    let mut tree = UiTree::new();
    let source =
        "import {mount,Text,desktop} from '@apus/runtime'; desktop.locale(); mount(()=>Text({children:'old'}))";
    engine.eval_module("initial", source, &mut tree).unwrap();
    let overflow = "for(let i=0;i<10000;i++) await 0";
    assert!(engine.reload_module("overflow", overflow, &mut tree).is_err());
    assert!(engine.take_desktop_requests().is_empty());
    assert!(engine.reload_module("broken", "throw Error('broken')", &mut tree).is_err());
    assert_eq!(tree.node_text(tree.root().unwrap()), Some("old"));
    let fresh = "import {mount,Text} from '@apus/runtime'; mount(()=>Text({children:'new'})); setTimeout(()=>__apus_copy_text('ok'), 12)";
    engine.reload_module("fresh", fresh, &mut tree).unwrap();
    assert_eq!(tree.node_text(tree.root().unwrap()), Some("new"));
    assert!(Arc::ptr_eq(engine.net.borrow().wake.0.lock().unwrap().as_ref().unwrap(), &wake));
    clock.advance(Duration::from_millis(12));
    engine.poll_timers(&mut tree).unwrap();
    assert_eq!(engine.take_copied_text().as_deref(), Some("ok"));
}

#[test]
fn cleanup_jobs_finish_before_the_next_event() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    let source = r#"import {mount,Text,onCleanup} from '@apus/runtime';
        mount(()=>{ onCleanup(()=>Promise.resolve().then(()=>__apus_copy_text('clean'))); return Text({children:'old'}) })"#;
    engine.eval_module("initial", source, &mut tree).unwrap();
    engine
        .reload_module("next", "import {mount,Text} from '@apus/runtime'; mount(()=>Text({children:'new'}))", &mut tree)
        .unwrap();
    assert_eq!(engine.take_copied_text().as_deref(), Some("clean"));
    assert!(!engine.runtime.is_job_pending());
}

#[test]
fn bridge_budget_bounds_module_and_callback_jobs() {
    for body in [
        "for(let i=0;i<10000;i++) await 0;",
        "let n=10000; function again(){ if(--n) Promise.resolve().then(again) } again();",
    ] {
        let mut engine = JsEngine::new().unwrap();
        let mut tree = UiTree::new();
        let source =
            format!("import {{mount, Text}} from '@apus/runtime'; mount(()=>Text({{children:'bad'}})); {body}");
        let error = engine.eval_module("overflow.js", &source, &mut tree).unwrap_err();
        assert!(error.to_string().contains("budget"), "{error}");
        assert_eq!(tree.node_count(), 0);
        assert!(engine.eval_module("next.js", "__apus_copy_text('late')", &mut tree).is_err());
        assert_eq!(engine.take_copied_text(), None);
    }
}

#[test]
fn bridge_budget_bounds_desktop_abort_retries() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    let source = r#"
        import {desktop} from '@apus/runtime';
        let retries = 100;
        function retry(){ if(--retries) desktop.locale().catch(retry) }
        retry();
        throw Error('rejected');
    "#;
    let error = engine.eval_module("retry.js", source, &mut tree).unwrap_err();
    assert!(error.to_string().contains("budget"), "{error}");
    assert!(engine.take_desktop_requests().is_empty());
    assert!(engine.eval_module("next.js", "", &mut tree).is_err());
}

#[test]
fn bridge_keeps_unread_clipboard_across_idle_and_failed_transactions() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine.eval_module("copy.js", "await 0; __apus_copy_text('first')", &mut tree).unwrap();
    engine.eval_module("idle.js", "", &mut tree).unwrap();
    assert!(engine.eval_module("bad.js", "__apus_copy_text('bad'); throw Error()", &mut tree).is_err());
    assert_eq!(engine.take_copied_text().as_deref(), Some("first"));
}

#[test]
fn quickjs_reactive_counter_updates_rust_ui_tree_on_click() {
    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();

    let script = r#"
        import { signal, memo, mount, View, Text } from "@apus/runtime";

        const count = signal(0);
        const doubled = memo(() => count() * 2);

        mount(() =>
            View({
                style: "padding: 20px; gap: 12px",
                children: [
                    Text({
                        style: "font-size: 20px",
                        get children() { return `Count: ${count()} (x2 = ${doubled()})`; },
                    }),
                    View({
                        style: "width: 120px; height: 40px; background: #3b82f6",
                        onClick: () => count.update((n) => n + 1),
                        children: [Text({ children: "Increment" })],
                    }),
                ],
            })
        );
    "#;

    assert!(engine.eval_module("counter.js", script, &mut tree).unwrap());
    tree.layout(400.0, 300.0).unwrap();

    let label_id = NodeId(1);
    let btn_id = NodeId(3);
    assert_eq!(tree.node_text(label_id), Some("Count: 0 (x2 = 0)"));

    let btn_rect = tree.node_rect(btn_id).expect("button layout rect");
    assert_eq!(btn_rect.w, 120.0);
    assert_eq!(btn_rect.h, 40.0);

    let (_btn, handler) = tree
        .dispatch_click(btn_rect.x + btn_rect.w / 2.0, btn_rect.y + btn_rect.h / 2.0)
        .expect("click inside Increment button");
    assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
    assert_eq!(tree.node_text(label_id), Some("Count: 1 (x2 = 2)"));

    assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
    assert_eq!(tree.node_text(label_id), Some("Count: 2 (x2 = 4)"));
}

#[test]
fn quickjs_show_and_for_reconcile_rust_ui_tree() {
    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();

    let script = r#"
        import { For, Show, mount, signal, Text, View } from "@apus/runtime";

        const open = signal(false);
        const items = signal([
            { id: "a", title: "First" },
            { id: "b", title: "Second" },
        ]);

        mount(() =>
            View({
                style: "padding: 10px",
                children: [
                    View({
                        style: "width: 100px; height: 30px",
                        onClick: () => {
                            open.set(true);
                            items.set([
                                { id: "b", title: "Second-Updated" },
                                { id: "c", title: "Third" },
                            ]);
                        },
                        children: [Text({ children: "Mutate" })],
                    }),
                    Show({
                        get when() { return open(); },
                        children: () => [Text({ children: "Panel Open" })],
                    }),
                    For({
                        get each() { return items(); },
                        key: (x) => x.id,
                        children: (item) => Text({ get children() { return item().title; } }),
                    }),
                ],
            })
        );
    "#;

    assert!(engine.eval_module("list.js", script, &mut tree).unwrap());
    tree.layout(400.0, 300.0).unwrap();
    let before_nodes = tree.node_count();

    let (_btn, handler) = tree.dispatch_click(20.0, 20.0).expect("click Mutate");
    assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
    assert_eq!(tree.node_count(), before_nodes + 1);
}

#[test]
fn quickjs_timers_microtasks_and_performance_now() {
    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();

    let script = r#"
        import { mount, signal, Text, View } from "@apus/runtime";

        const status = signal("init");
        const t0 = performance.now();
        let ticks = 0;

        Promise.resolve().then(() => {
            status.set(status() + ":micro");
        });

        const iv = setInterval(() => {
            ticks += 1;
            status.set(status() + `:iv${ticks}`);
            if (ticks >= 2) {
                clearInterval(iv);
            }
        }, 5);

        setTimeout(() => {
            const elapsed = performance.now() - t0;
            status.set(status() + (elapsed >= 0 ? ":to" : ":bad"));
        }, 15);

        mount(() => View({ children: [Text({ get children() { return status(); } })] }));
    "#;

    assert!(engine.eval_module("timers.js", script, &mut tree).unwrap());
    assert_eq!(tree.node_text(NodeId(1)), Some("init:micro"));
    assert!(engine.next_timer_delay().is_some());

    let deadline = Instant::now() + Duration::from_millis(250);
    while engine.next_timer_delay().is_some() && Instant::now() < deadline {
        if let Some(wait) = engine.next_timer_delay() {
            if !wait.is_zero() {
                std::thread::sleep(wait.min(Duration::from_millis(5)));
            }
        }
        let _ = engine.poll_timers(&mut tree).unwrap();
    }
    assert!(engine.next_timer_delay().is_none());
    let final_text = tree.node_text(NodeId(1)).unwrap_or("");
    assert!(final_text.contains(":iv1"), "got {final_text}");
    assert!(final_text.contains(":iv2"), "got {final_text}");
    assert!(final_text.contains(":to"), "got {final_text}");
}

#[test]
#[cfg(windows)]
fn quickjs_fetch_json_and_sse_streaming_over_loopback() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut conn, _)) = listener.accept() else { break };
            let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
            let mut req_bytes = Vec::new();
            let mut chunk = [0u8; 512];
            while !req_bytes.windows(4).any(|w| w == b"\r\n\r\n") {
                match conn.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req_bytes.extend_from_slice(&chunk[..n]),
                }
            }
            let head = String::from_utf8_lossy(&req_bytes);
            if head.starts_with("POST /echo") {
                let body = r#"{"ok":true,"msg":"hello-apus"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = conn.write_all(resp.as_bytes());
                let _ = conn.flush();
                let _ = conn.shutdown(std::net::Shutdown::Write);
                let mut drain = [0u8; 64];
                while conn.read(&mut drain).unwrap_or(0) > 0 {}
            } else {
                let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                let _ = conn.write_all(header.as_bytes());
                for part in ["event: token\ndata: Apus\n\n", "data: SSE\n\n"] {
                    let chunk = format!("{:x}\r\n{}\r\n", part.len(), part);
                    let _ = conn.write_all(chunk.as_bytes());
                    let _ = conn.flush();
                    std::thread::sleep(Duration::from_millis(10));
                }
                let _ = conn.write_all(b"0\r\n\r\n");
                let _ = conn.flush();
                let _ = conn.shutdown(std::net::Shutdown::Write);
            }
        }
    });

    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();
    let script = format!(
        r#"
        import {{ mount, signal, streamSSE, Text, View }} from "@apus/runtime";

        const fetched = signal("");
        const streamed = signal("");

        fetch("http://127.0.0.1:{port}/echo", {{
            method: "POST",
            headers: {{ "Content-Type": "application/json" }},
            body: JSON.stringify({{ ping: 1 }}),
        }})
            .then((r) => r.json())
            .then((d) => fetched.set(d.ok ? d.msg : "fail"))
            .catch((e) => fetched.set("err:" + e.message));

        streamSSE("http://127.0.0.1:{port}/sse", {{
            onEvent: (ev) => streamed.update((s) => s + `[${{ev.event}}:${{ev.data}}]`),
            onDone: () => streamed.update((s) => s + ":done"),
            onError: (e) => streamed.set("err:" + e.message),
        }});

        mount(() => View({{ children: [Text({{ get children() {{ return fetched(); }} }}), Text({{ get children() {{ return streamed(); }} }})] }}));
        "#
    );

    engine.eval_module("net.js", &script, &mut tree).unwrap();
    let (wake, wakes) = std::sync::mpsc::channel();
    engine.set_waker(Arc::new(move || {
        let _ = wake.send(());
    }));
    while engine.has_pending_net() {
        wakes.recv_timeout(Duration::from_secs(3)).expect("network event must wake an idle window");
        engine.poll_timers(&mut tree).unwrap();
    }
    let _ = server.join();

    assert_eq!(tree.node_text(NodeId(1)), Some("hello-apus"));
    assert_eq!(tree.node_text(NodeId(2)), Some("[token:Apus][message:SSE]:done"));
}

#[test]
fn quickjs_pointer_down_and_key_down_events_bind_and_dispatch() {
    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();
    let script = r#"
        import { Input, mount, signal, Text, View } from "@apus/runtime";

        const pos = signal("none");
        const key = signal("none");

        mount(() =>
            View({
                style: "width: 200px; height: 80px",
                onPointerDown: (e) => pos.set(`${e.x},${e.y}`),
                onKeyDown: (k) => key.set(k),
                children: [
                    Input({ style: "width: 120px; height: 30px" }),
                    Text({ get children() { return `${pos()}|${key()}`; } }),
                ],
            })
        );
    "#;
    assert!(engine.eval_module("events.js", script, &mut tree).unwrap());
    tree.layout(300.0, 200.0).unwrap();

    let (node, handler) = tree.dispatch_pointer_down(12.0, 7.0).expect("pointerdown handler");
    assert_eq!(node, NodeId(3));
    engine.dispatch_handler_pointer(handler, 12.0, 7.0, &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(2)), Some("12,7|none"));
    tree.dispatch_pointer_up();

    let input_rect = tree.node_rect(NodeId(1)).unwrap();
    tree.dispatch_click(input_rect.x + 5.0, input_rect.y + 5.0);
    tree.dispatch_pointer_up();
    let kd = tree.dispatch_key_down("undo").expect("keydown handler");
    assert_eq!(kd.node, NodeId(3));
    engine.dispatch_handler_arg(kd.handler, Some(&kd.key), &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(2)), Some("12,7|undo"));
}

#[cfg(windows)]
fn read_client_ws_frame(conn: &mut std::net::TcpStream) -> (u8, Vec<u8>) {
    use std::io::Read;

    let mut head = [0u8; 2];
    conn.read_exact(&mut head).expect("read ws header");
    let opcode = head[0] & 0x0f;
    assert!(head[1] & 0x80 != 0, "client frame must be masked");
    let len = match head[1] & 0x7f {
        126 => {
            let mut ext = [0u8; 2];
            conn.read_exact(&mut ext).expect("read ws length");
            u16::from_be_bytes(ext) as usize
        }
        127 => {
            let mut ext = [0u8; 8];
            conn.read_exact(&mut ext).expect("read ws length");
            u64::from_be_bytes(ext) as usize
        }
        n => n as usize,
    };
    let mut mask = [0u8; 4];
    conn.read_exact(&mut mask).expect("read ws mask");
    let mut payload = vec![0u8; len];
    conn.read_exact(&mut payload).expect("read ws payload");
    for (i, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[i % 4];
    }
    (opcode, payload)
}

#[test]
#[cfg(windows)]
fn quickjs_websocket_loopback_sends_receives_ping_and_closes() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().expect("accept ws");
        let _ = conn.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = conn.set_write_timeout(Some(Duration::from_secs(3)));
        let mut req = Vec::new();
        let mut chunk = [0u8; 512];
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = conn.read(&mut chunk).expect("read handshake");
            assert!(n > 0, "connection closed before handshake");
            req.extend_from_slice(&chunk[..n]);
        }
        let head = String::from_utf8_lossy(&req);
        let key = head
            .lines()
            .find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.trim().eq_ignore_ascii_case("sec-websocket-key").then(|| v.trim().to_string())
            })
            .expect("Sec-WebSocket-Key header");
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            net::ws_accept(&key)
        );
        conn.write_all(response.as_bytes()).unwrap();

        let (opcode, payload) = read_client_ws_frame(&mut conn);
        assert_eq!(opcode, 0x1);
        assert_eq!(String::from_utf8_lossy(&payload), "hello");

        conn.write_all(&[0x01, 5]).unwrap();
        conn.write_all(b"echo:").unwrap();
        conn.write_all(&[0x89, 0x02, b'h', b'b']).unwrap();
        conn.write_all(&[0x80, 5]).unwrap();
        conn.write_all(b"hello").unwrap();
        conn.flush().unwrap();

        let (opcode, payload) = read_client_ws_frame(&mut conn);
        assert_eq!(opcode, 0xA);
        assert_eq!(payload, b"hb");

        let (opcode, payload) = read_client_ws_frame(&mut conn);
        assert_eq!(opcode, 0x8);
        assert_eq!(u16::from_be_bytes([payload[0], payload[1]]), 1000);
        let mut reply = vec![0x88, payload.len() as u8];
        reply.extend_from_slice(&payload);
        conn.write_all(&reply).unwrap();
        conn.flush().unwrap();
    });

    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();
    let script = format!(
        r#"
        import {{ mount, signal, Text, View, WebSocket }} from "@apus/runtime";

        const status = signal("init");
        const ws = new WebSocket("ws://127.0.0.1:{port}/chat");
        ws.onopen = () => {{ status.set("open"); ws.send("hello"); }};
        ws.onmessage = (ev) => {{ status.set(status() + ":" + ev.data); ws.close(); }};
        ws.onclose = (ev) => {{ status.set(status() + ":closed:" + ev.code); }};
        ws.onerror = (ev) => {{ status.set("err:" + ev.message); }};
        mount(() => View({{ children: [Text({{ get children() {{ return status(); }} }})] }}));
        "#
    );

    engine.eval_module("ws.js", &script, &mut tree).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while engine.has_pending_net() && Instant::now() < deadline {
        let _ = engine.poll_timers(&mut tree).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = engine.poll_timers(&mut tree).unwrap();
    server.join().unwrap();

    assert_eq!(tree.node_text(NodeId(1)), Some("open:echo:hello:closed:1000"));
}

#[test]
fn quickjs_copy_text_bridge_exposes_requested_text() {
    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();
    let script = r#"
        import { copyText, mount, Text, View } from "@apus/runtime";
        mount(() => View({ children: [Text({ children: copyText("const x = 1;") ? "copied" : "missing" })] }));
    "#;
    engine.eval_module("copy.js", script, &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("copied"));
    assert_eq!(engine.take_copied_text().as_deref(), Some("const x = 1;"));
    assert_eq!(engine.take_copied_text(), None);
}

#[test]
fn quickjs_tokens_class_variants_data_and_context_roundtrip() {
    let mut engine = JsEngine::new().expect("create JsEngine");
    let mut tree = UiTree::new();
    let script = r##"
        import { createContext, mount, signal, Text, useContext, View } from "@apus/runtime";

        const Ctx = createContext("default");
        const dark = signal(true);
        const active = signal(false);

        function Label() {
            const label = useContext(Ctx);
            return Text({ children: label });
        }

        mount(() =>
            Ctx.Provider({
                value: "ctx-ok",
                children: () =>
                    View({
                        get tokens() {
                            return dark() ? { surface: "#112233", accent: "#3b6fe0" } : { surface: "#ffffff", accent: "#2563eb" };
                        },
                        class: { b: [["background", "var(--surface)"]], v: [[["data:active"], "background", "var(--accent)"]] },
                        get "data-active"() { return active(); },
                        onClick: () => { dark.set(false); active.set(true); },
                        children: [Label()],
                    }),
            })
        );
    "##;
    engine.eval_module("tokens.js", script, &mut tree).unwrap();
    tree.layout(200.0, 100.0).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("ctx-ok"));
    assert_eq!(
        tree.node_snapshot(NodeId(2)).unwrap().style.background.map(|c| c.to_array()),
        Some([0x11, 0x22, 0x33, 255])
    );

    let (_id, handler) = tree.dispatch_click(10.0, 10.0).expect("click root");
    engine.dispatch_handler(handler, &mut tree).unwrap();
    assert_eq!(
        tree.node_snapshot(NodeId(2)).unwrap().style.background.map(|c| c.to_array()),
        Some([0x25, 0x63, 0xeb, 255])
    );
}

#[test]
fn quickjs_hmr_reload_preserves_top_level_signals_and_rolls_back_on_error() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    let v1 = r##"
        import { Text, View, __hmrSignal, mount } from "@apus/runtime";
        const label = __hmrSignal("module:label#0", "v1");
        function App() {
            const count = __hmrSignal("App:count#0", 0);
            return View({
                onClick: () => { count.update((n) => n + 1); label.set("clicked"); },
                children: [Text({ get children() { return `${label()}:${count()}`; } })],
            });
        }
        mount(App);
    "##;
    engine.eval_module("app.js#1", v1, &mut tree).unwrap();
    tree.layout(200.0, 100.0).unwrap();
    let (_id, handler) = tree.dispatch_click(10.0, 10.0).expect("click v1");
    engine.dispatch_handler(handler, &mut tree).unwrap();
    let text_v1 = tree.snapshot_tree().into_iter().find_map(|n| n.text).unwrap();
    assert_eq!(text_v1, "clicked:1");

    let broken = r##"
        import { __hmrSignal, mount } from "@apus/runtime";
        const label = __hmrSignal("module:label#0", "v1");
        mount(() => { throw new Error("runtime boom " + label()); });
    "##;
    assert!(engine.reload_module("app.js#2", broken, &mut tree).is_err());
    let text_after_err = tree.snapshot_tree().into_iter().find_map(|n| n.text).unwrap();
    assert_eq!(text_after_err, "clicked:1");

    let v2 = r##"
        import { Text, View, __hmrSignal, mount } from "@apus/runtime";
        const label = __hmrSignal("module:label#0", "v1");
        function App() {
            const count = __hmrSignal("App:count#0", 0);
            return View({
                children: [Text({ get children() { return `reloaded:${label()}:${count()}`; } })],
            });
        }
        mount(App);
    "##;
    engine.reload_module("app.js#3", v2, &mut tree).unwrap();
    let text_v2 = tree.snapshot_tree().into_iter().find_map(|n| n.text).unwrap();
    assert_eq!(text_v2, "reloaded:clicked:1");
}

#[test]
fn quickjs_portal_focus_trap_semantics_events_and_measure_roundtrip() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    let script = r##"
        import { Portal, Text, View, mount, signal } from "@apus/runtime";
        const status = signal("init");
        let anchorRef = null;
        mount(() =>
            View({
                role: "main",
                onClick: () => status.set("parent-clicked"),
                onKeyDown: (e) => {
                    status.set("key:" + e.key);
                    e.preventDefault();
                },
                children: [
                    View({
                        ref: (el) => { anchorRef = el; },
                        focusable: true,
                        role: "button",
                        "aria-expanded": true,
                        style: { width: 100, height: 30 },
                        onClick: (e) => {
                            e.stopPropagation();
                            const r = anchorRef.getBoundingRect();
                            status.set(`child:${r.width}x${r.height}`);
                        },
                        children: [Text({ get children() { return status(); } })],
                    }),
                    Portal({
                        anchor: anchorRef,
                        placement: "bottom-start",
                        offset: 6,
                        trapFocus: true,
                        role: "dialog",
                        "aria-modal": true,
                        style: { width: 120, height: 50 },
                        onPointerDownOutside: () => status.set("outside"),
                        children: [View({ focusable: true, style: { width: 80, height: 24 } })],
                    }),
                ],
            })
        );
    "##;
    engine.eval_module("wave3.js", script, &mut tree).unwrap();
    tree.layout(400.0, 300.0).unwrap();
    engine.sync_layout_metrics(&tree);

    let snap = tree.snapshot_tree();
    assert!(snap
        .iter()
        .any(|n| n.role.as_deref() == Some("dialog") && n.aria.iter().any(|(k, v)| k == "modal" && v == "true")));

    let click_path = tree.dispatch_click_path(20.0, 10.0).unwrap();
    engine.dispatch_pointer_event_path("click", &click_path, 20.0, 10.0, &mut tree).unwrap();
    assert_eq!(tree.snapshot_tree().into_iter().find_map(|n| n.text).as_deref(), Some("child:100x30"));

    let (kd_path, kd_key) = tree.dispatch_key_down_path("escape").unwrap();
    let (_, prevented) = engine.dispatch_key_event_path(&kd_path, &kd_key, &mut tree).unwrap();
    assert!(prevented);
    assert_eq!(tree.snapshot_tree().into_iter().find_map(|n| n.text).as_deref(), Some("key:escape"));

    let (_, outside) = tree.dispatch_pointer_down_path(350.0, 250.0);
    engine.dispatch_outside_targets(&outside, 350.0, 250.0, &mut tree).unwrap();
    assert_eq!(tree.snapshot_tree().into_iter().find_map(|n| n.text).as_deref(), Some("outside"));
}

#[test]
fn quickjs_handler_error_discards_partial_ops_and_next_event_applies_cleanly() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    let script = r#"
        import { mount, signal, Text, View } from "@apus/runtime";

        const first = signal("a0");
        const second = signal("b0");

        mount(() =>
            View({
                style: "width: 300px; height: 200px",
                children: [
                    Text({ get children() { return first(); } }),
                    View({
                        style: "width: 100px; height: 30px",
                        onClick: () => {
                            first.set("a-bad");
                            throw new Error("boom");
                        },
                        children: [Text({ children: "Fail" })],
                    }),
                    Text({ get children() { return second(); } }),
                    View({
                        style: "width: 100px; height: 30px",
                        onClick: () => second.set("b-ok"),
                        children: [Text({ children: "Ok" })],
                    }),
                ],
            })
        );
    "#;
    engine.eval_module("txn.js", script, &mut tree).unwrap();
    tree.layout(300.0, 200.0).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("a0"));
    assert_eq!(tree.node_text(NodeId(4)), Some("b0"));

    let fail_rect = tree.node_rect(NodeId(3)).expect("fail button rect");
    let (_node, fail_handler) = tree.dispatch_click(fail_rect.x + 5.0, fail_rect.y + 5.0).expect("fail click target");
    assert!(engine.dispatch_handler(fail_handler, &mut tree).is_err());
    tree.dispatch_pointer_up();
    assert_eq!(tree.node_text(NodeId(1)), Some("a0"));
    assert_eq!(tree.node_text(NodeId(4)), Some("b0"));

    let ok_rect = tree.node_rect(NodeId(6)).expect("ok button rect");
    let (_node, ok_handler) = tree.dispatch_click(ok_rect.x + 5.0, ok_rect.y + 5.0).expect("ok click target");
    tree.dispatch_pointer_up();
    assert!(engine.dispatch_handler(ok_handler, &mut tree).unwrap());
    assert_eq!(tree.node_text(NodeId(4)), Some("b-ok"));
    assert_eq!(tree.node_text(NodeId(1)), Some("a0"));
}

#[test]
fn rejected_desktop_requests_settle_without_reviving_cancelled_work() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "desktop-rollback.js",
            r#"
        import {desktop, AbortController, signal, mount, View, Text} from '@apus/runtime';
        const old = new AbortController(), next = new AbortController(), label = signal('ok');
        desktop.minimize({signal: old.signal}).catch(() => {});
        desktop.locale().then(value => label.set(value));
        globalThis.status = '';
        mount(() => View({onClick(){
            old.abort();
            desktop.maximize({signal: next.signal}).catch(e => {
                globalThis.status = e.code;
                label.set('late');
            });
            throw Error('failed');
        },children:[Text({get children(){return label()}})]}));
    "#,
            &mut tree,
        )
        .unwrap();
    tree.layout(200., 100.).unwrap();
    let (_, handler) = tree.dispatch_click(5., 5.).unwrap();
    assert!(engine.dispatch_handler(handler, &mut tree).is_err());
    let requests = engine.take_desktop_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "locale");
    engine.eval_module("status.js", "if (globalThis.status !== 'ABORTED') throw Error('pending')", &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("ok"));
    engine.complete_desktop(requests[0].id, "", Some("en".into()), &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("en"));
}

#[test]
fn desktop_requests_cancel_and_resolve() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "desktop.js",
            r#"
 import {desktop,AbortController,signal,mount,Text} from "@apus/runtime";
 const v=signal("pending"); mount(()=>Text({get children(){return v()}}));
 const c=new AbortController(); desktop.minimize({signal:c.signal}).catch(e=>v.set(e.code)); c.abort();
 desktop.clientSize().then(s=>v.set(String(s.width)));
 desktop.openExternal("bad").catch(e=>v.set(e.code));
 "#,
            &mut tree,
        )
        .unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("ABORTED"));
    let q = engine.take_desktop_requests();
    assert_eq!(q.len(), 2);
    engine.complete_desktop(q[0].id, "", Some("[320,200]".into()), &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("320"));
    engine.complete_desktop(q[1].id, "INVALID_ARGUMENT", None, &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("INVALID_ARGUMENT"));
}

#[test]
fn failed_observer_preserves_other_updates_and_follow_up_layout() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "observers.js",
            r#"
        import {mount, View, Text, signal} from '@apus/runtime';
        const width = signal(80), seen = signal('');
        mount(() => View({ children: [
            View({style:{height:20}, onResize(){seen.set('bad'); throw Error('failed')}}),
            View({get style(){return {width:width(),height:20}}, onResize(e){
                seen.update(s => s + e.width + ',');
                if(e.width === 80) width.set(160);
            }}), Text({get children(){return seen()}})
        ]}));
    "#,
            &mut tree,
        )
        .unwrap();
    assert!(engine.advance_layout(&mut tree, 300., 200.).is_err());
    assert_eq!(tree.node_text(NodeId(3)), Some("80,160,"));
    assert!(!tree.has_pending_observers());
    assert!(!engine.advance_layout(&mut tree, 300., 200.).unwrap());
}

#[test]
fn layout_delivers_follow_up_resize_and_bounds_feedback() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "resize.js",
            r#"
        import {mount, View, Text, signal} from '@apus/runtime';
        const width = signal(80), seen = signal(0);
        mount(() => View({ children: [
            View({get style(){return {width:width(),height:40}}, onResize(e){
                seen.set(e.width);
                if(e.width === 80) width.set(160);
            }}), Text({get children(){return String(seen())}})
        ]}));
    "#,
            &mut tree,
        )
        .unwrap();
    assert!(!engine.advance_layout(&mut tree, 300., 200.).unwrap());
    assert_eq!(tree.node_text(NodeId(2)), Some("160"));
    engine
        .reload_module(
            "loop.js",
            r#"
        import {mount, View, signal} from '@apus/runtime';
        const width = signal(80);
        mount(() => View({ children: [View({get style(){return {width:width()}},
            onResize(e){width.set(e.width === 80 ? 160 : 80)}
        })]}));
    "#,
            &mut tree,
        )
        .unwrap();
    assert!(engine.advance_layout(&mut tree, 300., 200.).unwrap());
    assert!(engine.advance_layout(&mut tree, 300., 200.).unwrap());
}

#[test]
fn rejected_updates_preserve_live_handlers_and_allow_same_signal_retry() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "initial.js",
            r#"
        import {mount, View, Text, signal, memo, Show} from '@apus/runtime';
        const count = signal(0), label = memo(() => String(count()));
        let attempt = 0;
        mount(() => View({
            onClick(){
                count.set(1);
                if (++attempt === 1) throw Error('failed');
            },
            get style(){return {width: count() && attempt === 2 ? 'bad' : 100}},
            children:[Text({get children(){return label()}}),
                Show({get when(){return count()},children:()=>Text({children:'shown'})})]
        }));
    "#,
            &mut tree,
        )
        .unwrap();
    tree.layout(200., 100.).unwrap();
    let (_, handler) = tree.dispatch_click(5., 5.).unwrap();
    assert!(engine
        .reload_module(
            "invalid.js",
            r#"
        import {mount, View} from '@apus/runtime';
        mount(() => View({style:{width:'bad'}}));
    "#,
            &mut tree
        )
        .is_err());
    for _ in 0..2 {
        assert!(engine.dispatch_handler(handler, &mut tree).is_err());
        assert_eq!(tree.node_text(NodeId(1)), Some("0"));
    }
    assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
    assert_eq!(tree.node_text(NodeId(1)), Some("1"));
    assert!(tree.snapshot_tree().iter().any(|n| n.text.as_deref() == Some("shown")));
}

#[test]
fn removed_branch_does_not_emit_late_updates_for_its_own_trigger() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "branch.js",
            r#"
        import {mount, View, Show, signal, Text} from '@apus/runtime';
        const visible = signal(true);
        mount(() => View({ onClick: () => visible.set(false), children: [
            Show({get when(){return visible()}, children: () => Text({get children(){return String(visible())}})})
        ]}));
    "#,
            &mut tree,
        )
        .unwrap();
    tree.layout(200., 100.).unwrap();
    let (_, handler) = tree.dispatch_click(5., 5.).unwrap();
    assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
    assert!(!tree.snapshot_tree().iter().any(|n| n.text.is_some()));
}

#[test]
fn failed_timer_does_not_consume_other_callbacks_or_leak_microtasks() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "timers.js",
            r#"
        import {mount, Text, signal} from '@apus/runtime';
        const value = signal('');
        mount(() => Text({get children(){return value()}}));
        setTimeout(() => value.update(s => s + 'a'));
        setTimeout(() => {
            value.set('bad');
            clearTimeout(last);
            setTimeout(() => value.set('orphan'));
            queueMicrotask(() => value.set('late'));
            throw Error('failed');
        });
        const last = setTimeout(() => value.update(s => s + 'b'));
    "#,
            &mut tree,
        )
        .unwrap();
    assert!(engine.poll_timers(&mut tree).is_err());
    assert_eq!(tree.node_text(NodeId(1)), Some("ab"));
    assert!(engine.next_timer_delay().is_none());
    engine.eval_module("noop.js", "export {};", &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("ab"));
}

#[test]
fn failed_handler_microtasks_cannot_commit_in_the_next_dispatch() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "micro.js",
            r#"
        import {mount, View, Text, signal} from '@apus/runtime';
        const value = signal('ok');
        mount(() => View({onClick(){
            queueMicrotask(() => value.set('late'));
            throw Error('failed');
        }, children: [Text({get children(){return value()}})]}));
    "#,
            &mut tree,
        )
        .unwrap();
    tree.layout(200., 100.).unwrap();
    let (_, handler) = tree.dispatch_click(5., 5.).unwrap();
    assert!(engine.dispatch_handler(handler, &mut tree).is_err());
    engine.eval_module("noop.js", "export {};", &mut tree).unwrap();
    assert_eq!(tree.node_text(NodeId(1)), Some("ok"));
}

#[test]
#[cfg(windows)]
fn rejected_network_update_does_not_discard_following_messages() {
    let mut engine = JsEngine::new().unwrap();
    let mut tree = UiTree::new();
    engine
        .eval_module(
            "messages.js",
            r#"
        import {mount, Text, signal} from '@apus/runtime';
        const value = signal('');
        mount(() => Text({get children(){return value()}}));
        globalThis.__apus_ws_event = ({data}) => {
            value.update(s => s + data);
            if (data === 'bad') globalThis.__apus_commit([{op:'invalid'}]);
        };
    "#,
            &mut tree,
        )
        .unwrap();
    for data in ["before", "bad", "after"] {
        engine.net.borrow().tx.send(net::NetEvent::WsText { id: 1, data: data.into() }).unwrap();
    }
    assert!(matches!(engine.poll_timers(&mut tree), Err(JsError::HostBridge(_))));
    assert_eq!(tree.node_text(NodeId(1)), Some("beforeafter"));
    assert!(!engine.poll_timers(&mut tree).unwrap());
}
