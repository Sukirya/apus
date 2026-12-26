use super::*;
use crate::{ControlFlow, Window, WindowConfig};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn sample(checked: bool) -> Vec<AccessibleNode> {
    let node = |id, parent, name: &str, role: &str| AccessibleNode {
        id,
        parent,
        name: name.into(),
        role: role.into(),
        bounds: [5, 5, 100, 30],
        ..Default::default()
    };
    vec![
        node(1, None, "Tools", "group"),
        AccessibleNode { clickable: true, focusable: true, ..node(2, Some(1), "Save", "button") },
        AccessibleNode {
            checked: Some(checked),
            clickable: true,
            bounds: [5, 45, 100, 30],
            ..node(3, Some(1), "Show", "checkbox")
        },
        AccessibleNode { disabled: true, clickable: true, ..node(4, Some(1), "Blocked", "button") },
        AccessibleNode { expanded: Some(false), clickable: true, ..node(5, None, "More", "button") },
        node(6, None, "Options", "listbox"),
        AccessibleNode { selected: Some(false), clickable: true, ..node(7, Some(6), "One", "option") },
    ]
}

#[test]
fn uia_external_client() {
    let mut window = Window::create(WindowConfig::new("Apus UIA test", 300, 180)).unwrap();
    let script = r#"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$root=[System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]::new(HANDLE))
$walker=[System.Windows.Automation.TreeWalker]::ControlViewWalker
$cond=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,'apus-1')
$group=$root.FindFirst([System.Windows.Automation.TreeScope]::Children,$cond)
if (!$group -or $group.Current.Name -ne 'Tools') {throw "missing group $($root.Current.FrameworkId)"}
$button=$walker.GetFirstChild($group)
$check=$walker.GetNextSibling($button)
$blocked=$walker.GetLastChild($group)
if ($button.Current.Name -ne 'Save' -or $button.Current.ControlType.ProgrammaticName -ne 'ControlType.Button' -or $button.Current.BoundingRectangle.Width -le 0) {throw 'button metadata'}
if ($check.Current.Name -ne 'Show' -or $check.Current.ControlType.ProgrammaticName -ne 'ControlType.CheckBox' -or $blocked.Current.IsEnabled) {throw 'role or state'}
if ($walker.GetParent($check).Current.Name -ne 'Tools' -or $walker.GetPreviousSibling($check).Current.Name -ne 'Save') {throw 'bad navigation'}
$button.SetFocus()
for ($i=0;$i -lt 100 -and !$button.Current.HasKeyboardFocus;$i++) {Start-Sleep -Milliseconds 10}
if (!$button.Current.HasKeyboardFocus) {throw 'focus state'}
$button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
$toggle=$check.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
if ($toggle.Current.ToggleState -ne 'Off') {throw 'initial state'}
$toggle.Toggle()
for ($i=0;$i -lt 100 -and $toggle.Current.ToggleState -ne 'On';$i++) {Start-Sleep -Milliseconds 10}
if ($toggle.Current.ToggleState -ne 'On') {throw 'updated state'}
$more=$walker.GetNextSibling($group)
$expand=$more.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
$expand.Expand()
for ($i=0;$i -lt 100 -and $expand.Current.ExpandCollapseState -ne 'Expanded';$i++) {Start-Sleep -Milliseconds 10}
if ($expand.Current.ExpandCollapseState -ne 'Expanded') {throw 'expand'}
$expand.Collapse()
for ($i=0;$i -lt 100 -and $expand.Current.ExpandCollapseState -ne 'Collapsed';$i++) {Start-Sleep -Milliseconds 10}
if ($expand.Current.ExpandCollapseState -ne 'Collapsed') {throw 'collapse'}
$item=$walker.GetFirstChild($walker.GetNextSibling($more))
$selection=$item.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
$selection.Select()
for ($i=0;$i -lt 100 -and !$selection.Current.IsSelected;$i++) {Start-Sleep -Milliseconds 10}
if (!$selection.Current.IsSelected -or $selection.Current.SelectionContainer.Current.Name -ne 'Options') {throw 'selection'}
"#;
    let mut child = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &script.replace("HANDLE", &format!("{}", window.hwnd as isize)),
        ])
        .creation_flags(0x08000000)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut seen = vec![];
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        window.pump_pending(&mut |wh, event| {
            match event {
                WindowEvent::AccessibilityRequested => wh.update_accessibility(sample(false)),
                WindowEvent::AccessibilityAction { id, action } => {
                    seen.push((id, action));
                    let mut nodes = sample(seen.contains(&(3, AccessibleAction::Toggle)));
                    nodes[1].focused = true;
                    nodes[4].expanded = Some(action == AccessibleAction::Expand);
                    nodes[6].selected = Some(action == AccessibleAction::Select);
                    wh.update_accessibility(nodes);
                }
                _ => {}
            }
            ControlFlow::Continue
        });
        if start.elapsed() > Duration::from_secs(25) {
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{seen:?} {}", String::from_utf8_lossy(&result.stderr));
    use AccessibleAction::*;
    assert_eq!(seen, [(2, Focus), (2, Invoke), (3, Toggle), (5, Expand), (5, Collapse), (7, Select)]);
}

#[test]
fn detached_providers_cannot_target_reused_ids() {
    let window = Window::create(WindowConfig { visible: false, ..WindowConfig::new("Detached", 180, 100) }).unwrap();
    window.update_accessibility(sample(false));
    let old = window.automation.shared.current.read().unwrap().clone();
    let button = &old.nodes[&Some(2)].provider;
    window.update_accessibility(sample(false));
    assert!(Arc::ptr_eq(&old, &window.automation.shared.current.read().unwrap()));
    assert_eq!(old.nodes[&Some(4)].provider.queue(AccessibleAction::Invoke), UIA_E_ELEMENTNOTENABLED as Hr);
    assert_eq!(button.queue(AccessibleAction::Invoke), S_OK);
    let token = *window.automation.shared.pending.lock().unwrap().keys().next().unwrap();
    window.update_accessibility(vec![]);
    window.update_accessibility(sample(false));
    assert!(window.automation.take_action(token).is_none());
    let current = window.automation.shared.current.read().unwrap().clone();
    assert_ne!(current.nodes[&Some(2)].provider.runtime_id, button.runtime_id);
    assert_eq!(button.queue(AccessibleAction::Invoke), GONE);
    drop(window);
    assert!(old.nodes[&None].provider.snapshot().is_none());
}
