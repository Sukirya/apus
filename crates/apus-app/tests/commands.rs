use apus_app::App;

#[test]
fn preview_rejects_invalid_surface_sizes() {
    assert!(App::new("").preview(0, 32).is_err());
    assert!(App::new("").preview(u32::MAX, u32::MAX).is_err());
}

#[test]
fn check_waits_for_chained_commands_before_mount() {
    let source = r#"
        import {mount, Text} from '@apus/runtime';
        globalThis.__apus_desktop_result = (id, code, value) => {
            if (id === 1 && !code) Promise.resolve().then(() => __apus_desktop(2, 'invoke', 'finish', value));
            if (id === 2 && code === 'COMMAND_ERROR' && value === 'done') mount(() => Text({children: value}));
        };
        __apus_desktop(1, 'invoke', 'start', '{"x":1}');
    "#;
    let mut count = 0;
    App::new(source)
        .on_command(move |name, payload| {
            count += 1;
            match (count, name, payload) {
                (1, "start", r#"{"x":1}"#) => Ok("next".into()),
                (2, "finish", "next") => Err("done".into()),
                other => panic!("unexpected command {other:?}"),
            }
        })
        .check()
        .unwrap();
}

#[test]
fn preview_renders_command_result_after_unsupported_platform_request() {
    let source = r#"
        import {mount, Text, signal} from '@apus/runtime';
        const label = signal('pending');
        mount(() => Text({get children(){return label()}}));
        globalThis.__apus_desktop_result = (id, code, value) => {
            if (id === 1 && code === 'UNSUPPORTED') __apus_desktop(2, 'invoke', 'label', '');
            if (id === 2 && !code) label.set(value);
        };
        __apus_desktop(1, 'minimize', '', '');
    "#;
    let png = App::new(source).on_command(|_, _| Ok("ready".into())).preview(96, 32).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[16..24], &[0, 0, 0, 96, 0, 0, 0, 32]);
    let expected = App::new("import {mount, Text} from '@apus/runtime'; mount(() => Text({children:'ready'}));")
        .preview(96, 32)
        .unwrap();
    assert_eq!(png, expected);
}

#[test]
fn check_bounds_self_repeating_invocations() {
    let source = r#"
        globalThis.__apus_desktop_result = id => __apus_desktop(id + 1, 'invoke', 'repeat', '');
        __apus_desktop(1, 'invoke', 'repeat', '');
    "#;
    let error = App::new(source).on_command(|_, _| Ok(String::new())).check().unwrap_err();
    assert!(error.contains("did not stabilize"), "{error}");
}
