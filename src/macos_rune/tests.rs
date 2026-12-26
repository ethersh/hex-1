//! Runtime request/scheduling regressions; no settings writes.

use super::runtime::Runtime;
use super::*;

/// The pump ticks every frame only while the HUD animates; otherwise it
/// idles and senders wake it (#1378).
#[test]
fn the_pump_idles_unless_the_hud_animates() {
    assert!(pump_interval(true) < 0.02);
    assert!(pump_interval(false) >= 0.2);
    assert!(pump_pace_interval(PumpPace::Fast) < 0.02);
    assert!(pump_pace_interval(PumpPace::Active) >= 0.2);
    assert!(pump_pace_interval(PumpPace::Idle) >= 1.0);
}

#[test]
fn runtime_backs_off_tick_interval_when_idle() {
    let mut runtime = Runtime {
        settings: AppSettings::default(),
        recognition_start: None,
        listener_failure: Default::default(),
        event_reader: crate::desktop::events::EventReader::open(""),
        activity: Default::default(),
        last_completed_at: None,
        started_at: 0,
    };
    // Closed window, no dictation -> idle backoff.
    assert!(runtime.tick_interval(false) >= Duration::from_secs(1));
    // Open window -> active cadence.
    assert_eq!(runtime.tick_interval(true), RUNTIME_TICK);
    // Active dictation -> active cadence even with window closed.
    runtime.activity.state = Some(crate::desktop::events::VoiceState::Dictating);
    assert_eq!(runtime.tick_interval(false), RUNTIME_TICK);
    runtime.activity.state = Some(crate::desktop::events::VoiceState::Listening);
    assert!(runtime.tick_interval(false) >= Duration::from_secs(1));
    // Idle tick reports no change so the runtime skips rebuilding Published.
    assert!(!runtime.tick());
}

/// ⌘Tab back to Hex opens its closed window (#1298), but never for a
/// menu-bar-only Hex, an overlay that took the keyboard, or an open window.
#[test]
fn switching_to_hex_opens_its_closed_window() {
    assert!(reopen_on_activation(true, false, false));
    assert!(!reopen_on_activation(false, false, false));
    assert!(!reopen_on_activation(true, true, false));
    assert!(!reopen_on_activation(true, false, true));
}

/// Setup or a missing menu-bar item always opens the window; otherwise a
/// shown Dock icon opens it unless macOS started Hex at login (#1321), and a
/// hidden one never does. `hex app --hidden` opens it only without the
/// menu-bar item.
#[test]
fn login_item_launch_starts_without_the_window() {
    for setup_ready in [false, true] {
        for onboarding_completed in [false, true] {
            for status_item_available in [false, true] {
                for show_dock_icon in [false, true] {
                    let ready = setup_ready && onboarding_completed && status_item_available;
                    let launch = LaunchWindow::decide(
                        false,
                        false,
                        show_dock_icon,
                        setup_ready,
                        onboarding_completed,
                        status_item_available,
                    );
                    assert_eq!(launch.opens(true), !ready, "{launch:?} at login");
                    assert_eq!(
                        launch.opens(false),
                        !ready || show_dock_icon,
                        "{launch:?} opened by hand"
                    );
                    let hidden = LaunchWindow::decide(
                        true,
                        false,
                        show_dock_icon,
                        setup_ready,
                        onboarding_completed,
                        status_item_available,
                    );
                    assert_eq!(
                        hidden.opens(false),
                        !status_item_available,
                        "{hidden:?} hidden"
                    );
                }
            }
        }
    }
}

/// Labs > Start in the menu bar keeps a set-up launch windowless even with
/// the Dock icon shown, and still opens the window before setup and the
/// first-run tour, where there is nothing else to open Hex from.
#[test]
fn start_in_menu_bar_keeps_a_set_up_launch_windowless() {
    for show_dock_icon in [false, true] {
        let quiet = LaunchWindow::decide(false, true, show_dock_icon, true, true, true);
        assert_eq!(quiet, LaunchWindow::Quiet);
        assert!(!quiet.opens(true));
        assert!(!quiet.opens(false));
        assert_eq!(
            LaunchWindow::decide(false, true, show_dock_icon, false, true, true),
            LaunchWindow::Open
        );
        assert_eq!(
            LaunchWindow::decide(false, true, show_dock_icon, true, false, true),
            LaunchWindow::Open
        );
        assert_eq!(
            LaunchWindow::decide(false, true, show_dock_icon, true, true, false),
            LaunchWindow::Open
        );
    }
}
