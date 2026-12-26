use super::{WindowEvent, WM_CHAR, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION};
use windows_sys::Win32::UI::Input::Ime::{GCS_COMPSTR, GCS_RESULTSTR};

pub(super) fn handle(
    high_surrogate: &std::cell::Cell<Option<u16>>,
    msg: u32,
    code: u32,
    flags: u32,
    read: impl Fn(u32) -> Option<String>,
    mut emit: impl FnMut(WindowEvent),
) -> bool {
    let pending = high_surrogate.take();
    match msg {
        WM_CHAR => {
            let ch = match code {
                0xD800..=0xDBFF => {
                    high_surrogate.set(Some(code as u16));
                    return true;
                }
                0xDC00..=0xDFFF => pending.and_then(|hi| char::decode_utf16([hi, code as u16]).next()?.ok()),
                0..=0x1F | 0x7F => None,
                _ => char::from_u32(code),
            };
            if let Some(ch) = ch {
                emit(WindowEvent::TextInput(ch.to_string()));
            }
            true
        }
        WM_IME_COMPOSITION => {
            if flags == 0 {
                emit(WindowEvent::ImeComposition { text: String::new(), committed: false });
                return true;
            }
            if flags & (GCS_RESULTSTR | GCS_COMPSTR) == 0 {
                return false;
            }
            // Snapshot both strings before callbacks can change the input context.
            let result = (flags & GCS_RESULTSTR != 0).then(|| read(GCS_RESULTSTR)).flatten();
            let preedit = (flags & GCS_COMPSTR != 0).then(|| read(GCS_COMPSTR).unwrap_or_default());
            if let Some(text) = result {
                emit(WindowEvent::ImeComposition { text, committed: true });
            }
            if let Some(text) = preedit {
                emit(WindowEvent::ImeComposition { text, committed: false });
            }
            // Default processing of a result can generate character messages for the same text.
            true
        }
        WM_IME_ENDCOMPOSITION => {
            emit(WindowEvent::ImeComposition { text: String::new(), committed: false });
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn composition(text: &str, committed: bool) -> WindowEvent {
        WindowEvent::ImeComposition { text: text.into(), committed }
    }

    fn replay(messages: &[(u32, u32, u32)]) -> Vec<WindowEvent> {
        let mut events = Vec::new();
        let pending = std::cell::Cell::new(None);
        for &(msg, code, flags) in messages {
            let read = |index| match index {
                GCS_RESULTSTR => Some("中".into()),
                GCS_COMPSTR => Some("guo".into()),
                _ => unreachable!(),
            };
            let consumed = handle(&pending, msg, code, flags, read, |event| events.push(event));
            assert_eq!(consumed, msg != WM_IME_ENDCOMPOSITION, "message {msg:#x}, flags {flags:#x}");
        }
        events
    }

    #[test]
    fn window_cancel_then_type_repeated_and_supplementary_characters() {
        use super::super::{ControlFlow, SendMessageW, Window, WindowConfig, WindowHandle};

        let mut window =
            Window::create(WindowConfig { title: "apus-ime-test".into(), width: 200, height: 120, visible: false })
                .expect("create hidden Win32 window");
        let hwnd = window.state.handle.hwnd;
        let mut events = Vec::new();
        window.with_callback(
            &mut |_: &WindowHandle, event| {
                if matches!(event, WindowEvent::ImeComposition { .. } | WindowEvent::TextInput(_)) {
                    events.push(event);
                }
                ControlFlow::Continue
            },
            || {
                // SAFETY: The hidden window is live on this thread and these messages carry no pointers.
                unsafe {
                    SendMessageW(hwnd, WM_IME_COMPOSITION, 0, 0);
                    SendMessageW(hwnd, WM_CHAR, '中' as usize, 1);
                    SendMessageW(hwnd, WM_CHAR, '中' as usize, 1);
                    for unit in "𠮷".encode_utf16() {
                        SendMessageW(hwnd, WM_CHAR, unit as usize, 1);
                    }
                }
            },
        );
        assert_eq!(
            events,
            [
                composition("", false),
                WindowEvent::TextInput("中".into()),
                WindowEvent::TextInput("中".into()),
                WindowEvent::TextInput("𠮷".into())
            ]
        );
    }

    #[test]
    fn unpaired_surrogates_cannot_cross_a_composition_or_swallow_a_character() {
        let events = replay(&[
            (WM_CHAR, 0xD842, 1),
            (WM_IME_COMPOSITION, 0, 0),
            (WM_CHAR, 0xDFB7, 1),
            (WM_CHAR, 0xD842, 1),
            (WM_CHAR, '文' as u32, 1),
        ]);
        assert_eq!(events, [composition("", false), WindowEvent::TextInput("文".into())]);
    }

    #[test]
    fn cancel_clears_preedit_without_waiting_for_end() {
        let events = replay(&[(WM_IME_COMPOSITION, 0, GCS_COMPSTR), (WM_IME_COMPOSITION, 0, 0)]);
        assert_eq!(events, [composition("guo", false), composition("", false)]);
    }

    #[test]
    fn commit_and_next_preedit_share_one_message() {
        let events = replay(&[(WM_IME_COMPOSITION, 0, GCS_RESULTSTR | GCS_COMPSTR)]);
        assert_eq!(events, [composition("中", true), composition("guo", false)]);
    }

    #[test]
    fn commit_once_and_keep_repeated_typed_characters() {
        let events = replay(&[
            (WM_IME_COMPOSITION, 0, GCS_RESULTSTR),
            (WM_IME_ENDCOMPOSITION, 0, 0),
            (WM_CHAR, '中' as u32, 1),
            (WM_CHAR, '中' as u32, 1),
        ]);
        assert_eq!(
            events,
            [
                composition("中", true),
                composition("", false),
                WindowEvent::TextInput("中".into()),
                WindowEvent::TextInput("中".into()),
            ]
        );
    }
}
