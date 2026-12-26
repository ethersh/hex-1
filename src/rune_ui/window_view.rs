//! The settings window: its sidebar, the open pane, and what floats over them.

use super::*;

pub(super) fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let text_scale = cx.system_text_scale();
    cx.zoom(text_scale);
    ui.window_scale.observe(text_scale, cx.window_size());
    let dark = crate::labs::window_dark(&ui.settings.labs, cx.system_dark());
    let refined = crate::labs::refined_navigation(&ui.settings.labs);
    let p = controls::settings_paint(
        Paint::window_with(dark, cx.env().scale, refined).viewport(cx.window_size()),
        ui,
    )
    .landing(find_popover::landing(ui));
    #[cfg(hex_live_knobs)]
    let p = knobs::paint(p, ui);
    // The native title bar takes the window's background and light/dark mode,
    // so its text and buttons stay readable while Labs › Appearance forces a
    // theme. winit repaints the frame from the OS theme on every settings
    // broadcast, so `match_title_bar` records this frame's theme and a window
    // subclass re-applies it after each one while a theme is forced.
    #[cfg(target_os = "windows")]
    crate::windows::rune::match_title_bar(p.k.c.bg_deep, dark, cx.system_dark());
    // Menus and popovers mount above the page (rune-kit overlays).
    let mut layer = Vec::new();
    let (actions, body) = match ui.pane {
        _ if ui.labs_open => (
            labs::header_actions(ui, p),
            labs::page(ui, p, cx, &mut layer),
        ),
        Pane::General => (Vec::new(), general::pane(ui, p, &mut layer)),
        Pane::Shortcuts => shortcuts::pane(ui, p),
        Pane::Output => (
            Vec::new(),
            output::pane(ui, p, cx.is_reduced_motion(), &mut layer),
        ),
        Pane::Modes => modes::pane(ui, p, &mut layer),
        Pane::History => history::pane(ui, p, &mut layer),
        Pane::Meetings => meetings::pane(ui, p, &mut layer),
        #[cfg(hex_capture)]
        Pane::Annotate => (Vec::new(), capture::annotate_pane(ui, p, &mut layer)),
        #[cfg(hex_capture)]
        Pane::Capture => (Vec::new(), capture::pane(ui, p, &mut layer)),
        Pane::VoiceFilter => (Vec::new(), fun::pane(ui, p)),
        Pane::HudLab => hud_lab::pane(ui, p),
        Pane::Activity => activity::pane(ui, p),
        Pane::WhatsNew => (Vec::new(), whats_new::feed(ui, p)),
    };
    // A feature that is off names itself on its setup screen: no pane
    // header sits above it.
    let setup = !ui.labs_open
        && match ui.pane {
            Pane::Meetings => meetings::setup_shown(ui),
            #[cfg(hex_capture)]
            Pane::Annotate => capture::annotate_setup_shown(ui),
            _ => false,
        };
    let margin = tune!(p, panel_pad, 8.0);
    let mut panel = col()
        .key("panel")
        .role("main")
        .grow(1.0)
        .shrink()
        .mt(margin)
        .mr(margin)
        .mb(margin)
        .fill(tune!(p, panel_fill, surface, p.k.c.bg_base))
        .clip_soft(0.0);
    panel = controls::panel_surface(p, panel);
    if !setup {
        panel = panel
            .child(sidebar::pane_header_for(ui, p, actions))
            .children((!p.rows_v2).then(|| pane_header_rule(p)));
    }
    // With no header, the setup screen's empty top still moves the window.
    let body = if setup {
        sidebar::title_bar(body)
    } else {
        body
    };
    let panel = panel.child(body);
    // The OS window is the accessibility tree's root; this box adds nothing
    // to it.
    let window = row()
        .key("window")
        .role("none")
        .fill(tune!(p, window_fill, surface, p.k.c.bg_deep))
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .child(sidebar(ui, p, cx))
        .child(panel);
    explainer::sync_reduced_motion(ui, cx);
    match ui.modal {
        Some(Modal::ApiKey) => layer.extend(api_key::modal(ui, p)),
        Some(Modal::RemoteDictation) => layer.extend(picker::remote::modal(ui, p)),
        Some(Modal::Explainer) => layer.extend(explainer::modal(ui, cx, p)),
        Some(Modal::SoundSets) => layer.extend(sound_sets::modal(ui, p)),
        Some(Modal::Vocabulary) => layer.extend(vocabulary::modal(ui, p)),
        Some(Modal::Calls) => layer.extend(calls::modal(ui, p)),
        Some(Modal::HistoryStats) => {
            layer.extend(history::stats_modal(ui, p, cx).into_iter().flatten());
        }
        Some(Modal::AgentSetup) => layer.extend(agent_card::modal(ui, p)),
        #[cfg(hex_capture)]
        Some(Modal::RoutingRules) => layer.extend(scrawl::routing_rules::modal(ui, p)),
        None => {}
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    layer.extend(paste_picker::preview(ui, p));
    layer.extend(translate::preview(ui, p));
    if let Some(first_run) = onboarding_kit::live::overlay(ui, p, cx.is_reduced_motion()) {
        layer.push(first_run);
    }
    find_popover::layer(ui, p, window_lifecycle::viewport_size(cx), &mut layer);
    // A file drag shows over everything else in the window, the first run
    // included.
    layer.extend(drop_transcribe::overlay(ui, p));
    #[cfg(hex_live_knobs)]
    let root = knobs::root(ui, p, cx.window_size().0, window, layer);
    #[cfg(not(hex_live_knobs))]
    let root = rune_kit::root(window, layer);
    let root = root.on_window_focus(window_focused);
    // The lab off leaves the window with no drop target at all.
    if drop_transcribe::on(ui) {
        drop_transcribe::drop_target(root)
    } else {
        root
    }
}

fn window_focused(ui: &mut Ui, focused: bool, tx: &mut Tx) {
    explainer::window_focused(ui, focused, tx);
    if focused {
        ui.send(Request::Desktop(DesktopAction::WindowFocused));
        // An agent installed since, or a link made in a terminal, shows;
        // General and the onboarding finale also re-read Launch at login in
        // case the user changed approval in OS startup settings.
        if ui.pane == Pane::General {
            agent_card::refresh(ui);
        }
        if ui.pane == Pane::General || ui.tour.is_some() {
            ui.host.refresh_login_item(&mut ui.platform);
        }
    }
    // Screen Recording is often switched on in System Settings, so the
    // Annotate pane reads it again as soon as Hex comes back.
    #[cfg(hex_capture)]
    if focused && matches!(ui.pane, Pane::Annotate | Pane::Capture) && ui.platform.scrawl.is_some()
    {
        ui.ask(platform::PlatformRequest::Scrawl(
            platform::ScrawlRequest::Refresh,
        ));
        if ui.settings.labs.annotate_agent_install {
            ui.agents.refresh();
        }
    }
}
