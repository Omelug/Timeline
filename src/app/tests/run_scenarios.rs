use super::scenarios;
use super::{cleanup, temp_app};

fn run_scenario(s: &scenarios::Scenario) {
    let (mut app, dir) = temp_app();
    for step in s.steps {
        if let Err(msg) = (step.run)(&mut app) {
            cleanup(dir);
            panic!("step '{}' failed: {}", step.label, msg);
        }
    }
    cleanup(dir);
}

#[test]
fn scenario_create_event() {
    run_scenario(&scenarios::ALL[0]);
}

#[test]
fn scenario_events_and_connection() {
    run_scenario(&scenarios::ALL[1]);
}

#[test]
fn scenario_tag_creation() {
    run_scenario(&scenarios::ALL[2]);
}
