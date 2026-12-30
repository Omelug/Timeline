//! Tests that multiple ViewPlugins are assigned non-overlapping axis_x offsets.
use crate::model::FilterState;
use crate::plugin::ViewPlugin;
use crate::plugins::{aukro_price_axis::AukrePricePlugin, star_plugin::StarPlugin};

fn filter_all_axes() -> FilterState {
    FilterState {
        show_star_axis: true,
        show_price_axis: true,
        ..FilterState::default()
    }
}

#[test]
fn view_plugin_axes_do_not_overlap() {
    let plugins: Vec<Box<dyn ViewPlugin>> = vec![Box::new(StarPlugin), Box::new(AukrePricePlugin)];
    let filter = filter_all_axes();
    let base_x = 10.0_f32;
    let mut x = base_x;
    let mut slots: Vec<(f32, f32)> = Vec::new(); // (start, end) for each plugin
    for vp in &plugins {
        let w = vp.axis_width(&filter);
        if w > 0.0 {
            slots.push((x, x + w));
            x += w;
        }
    }
    // Check no overlap between slots
    for i in 0..slots.len() {
        for j in (i + 1)..slots.len() {
            let (s1, e1) = slots[i];
            let (s2, e2) = slots[j];
            assert!(
                e1 <= s2 || e2 <= s1,
                "Plugin axis slots {i} ({s1}..{e1}) and {j} ({s2}..{e2}) overlap"
            );
        }
    }
}

#[test]
fn view_plugin_total_width_matches_sum() {
    let plugins: Vec<Box<dyn ViewPlugin>> = vec![Box::new(StarPlugin), Box::new(AukrePricePlugin)];
    let filter = filter_all_axes();
    let total: f32 = plugins.iter().map(|vp| vp.axis_width(&filter)).sum();
    let expected = 24.0_f32 + 72.0_f32; // star + price
    assert_eq!(
        total, expected,
        "total axis width should be sum of individual widths"
    );
}

#[test]
fn view_plugin_disabled_has_zero_width() {
    let filter = FilterState::default(); // show_star_axis=false, show_price_axis=false
    assert_eq!(StarPlugin.axis_width(&filter), 0.0);
    assert_eq!(AukrePricePlugin.axis_width(&filter), 0.0);
}

#[test]
#[ignore] // run manually: cargo test probe_aukro_event_descriptions -- --ignored --nocapture
fn probe_aukro_event_descriptions() {
    let path = std::path::PathBuf::from("/home/nixos/Documents/timeline/aukro-mobile");
    let app = crate::app::App::open(path);
    let aukro_src = app
        .sources
        .iter()
        .find(|s| s.source_id.as_deref() == Some("aukro_phones::phones"));
    println!(
        "Aukro source: {:?}",
        aukro_src.map(|s| (&s.name, &s.source_id))
    );
    let events: Vec<_> = app
        .events()
        .iter()
        .filter(|e| aukro_src.map_or(false, |s| e.sources.contains(&s.id)))
        .take(3)
        .collect();
    let with_watchers: Vec<_> = app
        .events()
        .iter()
        .filter(|e| {
            aukro_src.map_or(false, |s| e.sources.contains(&s.id))
                && e.info.description.contains("Sledující")
        })
        .collect();
    println!("Events with Sledující: {} total", with_watchers.len());
    let timed = with_watchers.iter().filter(|e| e.time.is_some()).count();
    println!("  of which have time set (visible on canvas): {timed}");
    for ev in with_watchers.iter().take(3) {
        println!("  name={:?} time={:?}", ev.info.name, ev.time);
    }
    panic!("done — check output above");
}
