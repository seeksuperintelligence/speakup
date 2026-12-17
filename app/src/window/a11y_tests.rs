//! What a screen reader finds on each page of the demo: every control has a name, and states are told.

use crate::{app, demo, window::{MainWindow, Section}};
use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext, px, size};
use serde_json::Value;

/// The nodes of the accessibility tree GPUI last sent to macOS, on `section`.
fn nodes(section: Section, cx: &mut TestAppContext) -> Vec<Value> {
    let (settings, backend) = demo::backend();
    cx.update(|cx| app::init(settings, backend, cx));
    let window = cx.open_window(size(px(780.), px(1200.)), MainWindow::new);
    window.update(cx, |main, window, cx| main.go(section, window, cx)).unwrap();
    VisualTestContext::from_window(AnyWindowHandle::from(window), cx).simulate_accessibility_activation();
    cx.run_until_parked();
    let json = window.update(cx, |_, window, _| window.debug_a11y_tree_json()).unwrap().expect("a tree");
    let tree: Value = serde_json::from_str(&json).unwrap();
    tree["nodes"].as_object().unwrap().values().map(|node| node["aria"].clone()).collect()
}

fn find<'a>(nodes: &'a [Value], role: &str, label: &str) -> &'a Value {
    nodes.iter().find(|n| n["role"] == role && n["label"] == label).unwrap_or_else(|| panic!("no {role} {label:?}"))
}

fn every_control_has_a_name(nodes: &[Value]) {
    for node in nodes {
        let pressed = node["on_action"].as_array().is_some_and(|actions| actions.iter().any(|a| a == "Click"));
        let named = node["label"].as_str().is_some_and(|label| !label.is_empty());
        let group = node["role"] == "RadioGroup" || node["role"] == "ProgressIndicator";
        assert!(named || !(pressed || group), "no name: {node}");
    }
}

#[gpui::test]
fn the_models_page_names_and_tells(cx: &mut TestAppContext) {
    let nodes = nodes(Section::Models, cx);
    every_control_has_a_name(&nodes);
    assert_eq!(find(&nodes, "Button", "Right Option, Hold to talk")["on_action"][0], "Click");
    assert_eq!(find(&nodes, "Group", "Parakeet Unified")["description"], "In use");
    let bar = nodes.iter().find(|n| n["role"] == "ProgressIndicator").expect("the demo downloads one");
    assert_eq!((bar["min_numeric_value"].as_f64(), bar["max_numeric_value"].as_f64()), (Some(0.), Some(100.)));
}

#[gpui::test]
fn the_settings_page_names_its_choices(cx: &mut TestAppContext) {
    let nodes = nodes(Section::Settings, cx);
    every_control_has_a_name(&nodes);
    assert_eq!(find(&nodes, "RadioGroup", "To talk")["role"], "RadioGroup");
    assert_eq!(find(&nodes, "RadioGroup", "Keep")["role"], "RadioGroup");
    // Named by what they do, not by the word on them or the example in them.
    assert_eq!(find(&nodes, "Button", "Delete everything")["on_action"][0], "Click");
    find(&nodes, "TextInput", "When I say");
    find(&nodes, "TextInput", "Write");
}

#[gpui::test]
fn the_history_page_names_its_controls(cx: &mut TestAppContext) {
    every_control_has_a_name(&nodes(Section::History, cx));
}
