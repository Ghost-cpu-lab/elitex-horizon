//! Elite X Quality Guns on Horizon: the hooks. The gun rules live in `elitex_engine` (src/engine).

use mod_api::{
    self, ArmPose, CalculatePlayerTurnEvent, ClientHost, ClientResourcesReloadedEvent,
    ClientTickPostEvent, ComputeFovEvent, Flow, GetArmPoseEvent, GuiLayerPreEvent,
    GuiRenderPostEvent, Hooks, HostSide, InteractionKey, InteractionKeyMappingTriggeredEvent,
    PlayerLoggedOutEvent, Registrar, RegistrationContext, RenderFramePreEvent, RenderHandEvent,
    RightClickBlockEvent, ScreenMouseButtonPressedPreEvent, ScreenMouseScrolledPreEvent,
    ScreenRenderPostEvent, ServerHost, ServerTickEvent, SubmitCustomGeometryEvent,
};

mod hooks;

/// A line in the game's log, marked as this mod's.
#[macro_export]
macro_rules! elog {
    ($($arg:tt)*) => { eprintln!("[elitex] {}", format!($($arg)*)) };
}

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        hooks::net::register(r);
        hooks::server::register(r);
        hooks::client::register(r);
        hooks::vfx::register(r);
        hooks::bench::register(r);
        let _ = hooks::catalog::catalog();
    }

    fn server_tick(&self, host: &mut dyn ServerHost, _event: &mut ServerTickEvent<'_>) {
        hooks::server::tick(host);
    }

    fn player_logged_out(&self, _host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        hooks::server::logged_out(event.player);
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        hooks::client::tick(host);
    }

    fn client_resources_reloaded(
        &self,
        _host: &mut dyn ClientHost,
        _event: &mut ClientResourcesReloadedEvent,
    ) {
        hooks::render::clear_cache();
        hooks::bench::clear_cache();
    }

    fn render_frame_pre(&self, host: &mut dyn ClientHost, _event: &mut RenderFramePreEvent) {
        hooks::bench::poll_client(host);
        hooks::client::frame(host);
    }

    fn right_click_block(
        &self,
        host: HostSide<'_>,
        event: &mut RightClickBlockEvent<'_>,
    ) -> Flow {
        hooks::bench::right_click_block(host, event)
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        hooks::bench::screen_render_post(host, event);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        hooks::bench::screen_mouse_pressed(host, event)
    }

    fn screen_mouse_scrolled_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        hooks::bench::screen_mouse_scrolled(host, event)
    }

    fn render_hand(
        &self,
        host: &dyn ClientHost,
        event: &mut RenderHandEvent<'_, '_>,
    ) -> Flow {
        hooks::render::render_hand(host, event, hooks::client::hand_snapshot(host))
    }

    fn submit_custom_geometry(
        &self,
        _host: &dyn ClientHost,
        event: &mut SubmitCustomGeometryEvent<'_>,
    ) {
        hooks::vfx::render_world(event.draw);
    }

    fn get_arm_pose(
        &self,
        host: &dyn ClientHost,
        event: &mut GetArmPoseEvent<'_>,
    ) -> Option<ArmPose> {
        let id = event.stack.item().id(host);
        if hooks::catalog::catalog().get(&id).is_some() {
            return Some(ArmPose::CrossbowHold);
        }
        None
    }

    /// With a gun in hand the attack and use keys are the trigger and the sights, not a punch or a use.
    fn interaction_key_mapping_triggered(
        &self,
        host: &mut dyn ClientHost,
        event: &mut InteractionKeyMappingTriggeredEvent,
    ) -> Flow {
        if matches!(event.key, InteractionKey::Attack | InteractionKey::Use)
            && hooks::client::holds_gun(host)
        {
            if event.key == InteractionKey::Attack {
                hooks::client::queue_press();
            }
            event.cancelled = true;
            event.swing_hand = false;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn compute_fov(&self, _host: &dyn ClientHost, event: &mut ComputeFovEvent) {
        event.degrees = hooks::client::fov(event.degrees);
    }

    fn calculate_player_turn(&self, _host: &dyn ClientHost, event: &mut CalculatePlayerTurnEvent) {
        event.mouse_sensitivity = hooks::client::sensitivity(event.mouse_sensitivity);
    }

    fn gui_layer_pre(&self, host: &dyn ClientHost, event: &mut GuiLayerPreEvent<'_>) -> Flow {
        // Hide the vanilla `+` crosshair whenever holding an Elite X gun — we draw our own
        // dynamic tactical hipfire crosshair & centered ADS aiming dot in `client::hud`.
        if event.layer == "minecraft:crosshair" && hooks::client::holds_gun(host) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn gui_render_post(&self, _host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>) {
        if !event.gui_hidden {
            hooks::client::hud(event.batch);
        }
    }
}
