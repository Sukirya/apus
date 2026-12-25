use super::*;
use apus_runtime::NodeId;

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
    let deadline = Instant::now() + Duration::from_secs(3);
    while engine.has_pending_net() && Instant::now() < deadline {
        let _ = engine.poll_timers(&mut tree).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = engine.poll_timers(&mut tree).unwrap();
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
