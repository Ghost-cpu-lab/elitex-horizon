//! Elite X Gun Smith Table (`elitex:elitebench`):
//! - 3D Bedrock `.geo.json` Block Entity renderer (`BenchPart`) with horizontal `facing` rotation
//!   and `draw.keep()` geometry caching
//! - Right-click interaction (`right_click_block`) opening a custom tactical crafting GUI
//! - Interactive `ModScreen` (`elitex`) with 9 category tabs, scrollable recipe list, weapon
//!   stats preview, live inventory ingredient counts, and clickable `FABRICAR` button
//! - Authoritative server-side crafting handler (`craft_on_server`).

use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use elitex_engine::geo::Geo;
use elitex_engine::gun::FireMode;
use elitex_engine::json::Json;
use elitex_engine::stack::GunStack;
use mod_api::item::item_stack::ItemStack;
use mod_api::{
    BlockEntityPart, BlockEntityRenderBoundingBoxEvent, BlockEntitySubmitEvent, BlockMetadata,
    BlockPart, BlockUpdateFlags, ClientHost, DrawContext, EntityPlaceEvent, Flow, Hand, Host,
    HostBlockStates, HostSide, Identifier, InteractionResult, ItemKey, ItemPart, ModelPart,
    ModelPolygon, ModelVertex, OnBlockPlacedByEvent, PackType, PartPose, PlayerDestroyedBlockEvent,
    PlayerRef, Registrar, RightClickBlockEvent, ScreenMouseButtonPressedPreEvent,
    ScreenMouseScrolledPreEvent, ScreenRenderPostEvent, ServerHost, SoundPlay, SoundSource,
};

use super::bench_recipes::{BenchRecipe, Category, RECIPES};
use super::catalog::catalog;
use super::net::{self, CraftBench};
use super::stack_nbt;

const MOD_ID: &str = "elitex";
const BENCH_BLOCK: &str = "elitex:elitebench";
const BENCH_PART_BLOCK: &str = "elitex:elitebench_part";
const BENCH_GEO: &str = "elitex:tacz/geo/block/elitebench.json";
const BENCH_SPRITE: &str = "elitex:entity/tacz/block/uv/elitebench";

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now_s() -> f64 {
    START.elapsed().as_secs_f64()
}

// ============================================================================
// 1. 3D Block Entity Renderer (`BenchPart`)
// ============================================================================

static BENCH_MODEL: LazyLock<Mutex<Option<Option<Arc<ModelPart>>>>> =
    LazyLock::new(|| Mutex::new(None));

pub fn clear_cache() {
    if let Ok(mut g) = BENCH_MODEL.lock() {
        *g = None;
    }
}

fn load_bench_model(host: &dyn ClientHost) -> Option<Arc<ModelPart>> {
    let mut g = BENCH_MODEL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = g.as_ref() {
        return cached.clone();
    }
    let loaded = (|| -> Option<Arc<ModelPart>> {
        let id = Identifier::parse(BENCH_GEO).ok()?;
        let bytes = host.resource(PackType::ClientResources, &id)?;
        let text = std::str::from_utf8(&bytes).ok()?;
        let json = Json::parse(text).ok()?;
        let geo = Geo::parse(&json).ok()?;
        Some(Arc::new(build_static_geo(&geo)))
    })();
    if loaded.is_none() {
        crate::elog!("failed to load 3D model {BENCH_GEO}");
    }
    *g = Some(loaded.clone());
    loaded
}

fn build_static_geo(geo: &Geo) -> ModelPart {
    fn build_bone(geo: &Geo, idx: usize) -> ModelPart {
        let b = &geo.bones[idx];
        let polys: Vec<ModelPolygon> = b
            .faces
            .iter()
            .map(|f| {
                let verts = f.v.map(|v| ModelVertex::new(v.pos, v.uv[0], v.uv[1]));
                ModelPolygon::new(verts, f.normal)
            })
            .collect();
        let children: Vec<(String, ModelPart)> = b
            .children
            .iter()
            .map(|&c| (geo.bones[c].name.clone(), build_bone(geo, c)))
            .collect();
        ModelPart::new(
            polys,
            children,
            PartPose::offset_and_rotation(
                b.pos[0], b.pos[1], b.pos[2], b.rot[0], b.rot[1], b.rot[2],
            ),
        )
    }
    let children = geo
        .roots
        .iter()
        .map(|&r| (geo.bones[r].name.clone(), build_bone(geo, r)))
        .collect();
    ModelPart::new(Vec::new(), children, PartPose::ZERO)
}

struct BenchPart;

#[mod_api::horizon_part]
impl BlockPart for BenchPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for BenchPart {
    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let Some(model) = load_bench_model(host) else {
            return;
        };
        let states = host.block_states();
        let facing = states
            .property((&event.state).into(), "facing")
            .ok()
            .flatten()
            .unwrap_or("north");
        // Matches TACZ `GunSmithTableRenderer.render` + `GunSmithTableBlockB.parseRotation`:
        let rot_y = match facing {
            "south" => 0.0f32,
            "west" => 90.0,
            "north" => 180.0,
            "east" => 270.0,
            _ => 180.0,
        };
        let draw = &mut *event.draw;
        draw.push();
        draw.translate([0.5, 1.5, 0.5]);
        draw.rotate_about([0.0, 0.0, 1.0], -180.0, [0.0; 3]);
        draw.rotate_about([0.0, 1.0, 0.0], -rot_y, [0.0; 3]);
        draw.model_part(&model, BENCH_SPRITE, 0xFFFFFF);
        draw.pop();
        draw.keep();
    }

    fn block_entity_render_bounding_box(
        &self,
        _host: &dyn ClientHost,
        event: &mut BlockEntityRenderBoundingBoxEvent<'_>,
    ) {
        // The bench poly_mesh is ~2.03 blocks wide x 1.75 tall x 1.02 deep.
        *event.bounds = [-1.5, 0.0, -1.5, 2.5, 2.5, 2.5];
    }
}

/// World-block offset from the primary `elitex:elitebench` block to its companion
/// `elitex:elitebench_part` block, matching the 2-block-wide 3D `elitebench.json` mesh.
fn partner_offset(facing: &str) -> [i32; 3] {
    match facing {
        "south" => [-1, 0, 0],
        "west" => [0, 0, 1],
        "north" => [1, 0, 0],
        "east" => [0, 0, -1],
        _ => [1, 0, 0],
    }
}

fn add_pos(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub_pos(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn is_bench_block(name: &str) -> bool {
    name == BENCH_BLOCK || name == BENCH_PART_BLOCK
}

fn is_replaceable_block(name: &str) -> bool {
    matches!(
        name,
        "minecraft:air"
            | "minecraft:cave_air"
            | "minecraft:void_air"
            | "minecraft:short_grass"
            | "minecraft:tall_grass"
            | "minecraft:fern"
            | "minecraft:large_fern"
            | "minecraft:dead_bush"
            | "minecraft:snow"
            | "minecraft:water"
            | "minecraft:vine"
            | "minecraft:seagrass"
            | "minecraft:leaf_litter"
            | "minecraft:wildflowers"
    )
}

struct BenchItemPart;

#[mod_api::horizon_part]
impl ItemPart for BenchItemPart {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        if host.block_states().name(event.state.block()) != Ok(BENCH_BLOCK) {
            return;
        }
        let facing = host
            .block_states()
            .property((&event.state).into(), "facing")
            .ok()
            .flatten()
            .unwrap_or("north")
            .to_owned();
        let Some(level) = event.placer.and_then(|p| p.level(host)) else {
            return;
        };
        let other_pos = add_pos(event.pos, partner_offset(&facing));
        let Some(part_state) = host.block_state_id(&format!("{BENCH_PART_BLOCK}[facing={facing}]"))
        else {
            return;
        };
        let _ = level.set_block(
            host,
            other_pos,
            part_state,
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        );
    }
}

/// Registers the `elitex:elitebench` block entity type, 3D renderer, and 2-block placement handler.
pub fn register(r: &mut dyn Registrar) {
    let key = r
        .block_entity_type("elitebench")
        .blocks(&[BENCH_BLOCK])
        .build();
    if let Err(e) = r.block_entity_part(&key, BenchPart) {
        crate::elog!("could not attach BenchPart: {e}");
    }
    let item_key = r.item_key(BENCH_BLOCK);
    r.item_part(item_key, BenchItemPart);
}

/// Prevents placing `elitex:elitebench` when the adjacent 2nd block cell is obstructed.
pub fn entity_place(host: &mut dyn ServerHost, event: &mut EntityPlaceEvent) -> Flow {
    if host.block_states().name(event.state.block()) != Ok(BENCH_BLOCK) {
        return Flow::Continue;
    }
    let facing = host
        .block_states()
        .property((&event.state).into(), "facing")
        .ok()
        .flatten()
        .unwrap_or("north")
        .to_owned();
    let Some(level) = event.placer.and_then(|e| e.level(host)) else {
        return Flow::Continue;
    };
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    let other_pos = add_pos(pos, partner_offset(&facing));
    let Some(existing) = level.block_state(host, other_pos) else {
        event.cancelled = true;
        return Flow::Cancel;
    };
    let existing_name = host
        .block_states()
        .name(existing.block())
        .unwrap_or("")
        .to_owned();
    if !is_replaceable_block(&existing_name) {
        event.cancelled = true;
        return Flow::Cancel;
    }
    Flow::Continue
}

/// Removes the companion half when either half of the 2-block bench is broken by a player.
pub fn player_destroyed_block(host: &mut dyn ServerHost, event: &mut PlayerDestroyedBlockEvent) {
    let Ok(name) = host.block_states().name(event.state.block()).map(str::to_owned) else {
        return;
    };
    if !is_bench_block(&name) {
        return;
    }
    let facing = host
        .block_states()
        .property((&event.state).into(), "facing")
        .ok()
        .flatten()
        .unwrap_or("north")
        .to_owned();
    let Some(level) = host.players().acting_player().and_then(|p| p.level(host)) else {
        return;
    };
    let off = partner_offset(&facing);
    let (other_pos, expected_partner) = if name == BENCH_BLOCK {
        (add_pos(event.pos, off), BENCH_PART_BLOCK)
    } else {
        (sub_pos(event.pos, off), BENCH_BLOCK)
    };
    if let Some(other_state) = level.block_state(host, other_pos) {
        if host.block_states().name(other_state.block()) == Ok(expected_partner) {
            let _ = level.remove_block(host, other_pos, false);
        }
    }
}

// ============================================================================
// 2. Right-Click Interaction
// ============================================================================

pub fn right_click_block(host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> Flow {
    if event.click.hand != Hand::Main {
        return Flow::Continue;
    }
    let pos = event.click.pos;
    match host {
        HostSide::Client(client) => {
            let Some(player) = client.local_player() else {
                return Flow::Continue;
            };
            if player.entity().is_crouching(client) == Some(true) {
                return Flow::Continue;
            }
            let Some(level) = player.level(client) else {
                return Flow::Continue;
            };
            let Some(state) = level.block_state(client, pos) else {
                return Flow::Continue;
            };
            if !client
                .block_states()
                .name(state.block())
                .is_ok_and(is_bench_block)
            {
                return Flow::Continue;
            }
            open_gui(client);
            *event.cancellation_result = InteractionResult::Success;
            event.cancelled = true;
            Flow::Cancel
        }
        HostSide::Server(server) => {
            let Some(player) = server.player(event.click.player) else {
                return Flow::Continue;
            };
            if player.entity().is_crouching(server) == Some(true) {
                return Flow::Continue;
            }
            let Some(level) = player.level(server) else {
                return Flow::Continue;
            };
            let Some(state) = level.block_state(server, pos) else {
                return Flow::Continue;
            };
            let Ok(block_name) = server.block_states().name(state.block()).map(str::to_owned) else {
                return Flow::Continue;
            };
            if !is_bench_block(&block_name) {
                return Flow::Continue;
            }
            // Auto-heal older worlds where `elitex:elitebench` was placed before `elitebench_part` existed.
            if block_name == BENCH_BLOCK {
                let facing = server
                    .block_states()
                    .property((&state).into(), "facing")
                    .ok()
                    .flatten()
                    .unwrap_or("north")
                    .to_owned();
                let other_pos = add_pos(pos, partner_offset(&facing));
                if let Some(other_state) = level.block_state(server, other_pos) {
                    let other_name = server
                        .block_states()
                        .name(other_state.block())
                        .unwrap_or("")
                        .to_owned();
                    if is_replaceable_block(&other_name) {
                        if let Some(part_state) =
                            server.block_state_id(&format!("{BENCH_PART_BLOCK}[facing={facing}]"))
                        {
                            let _ = level.set_block(
                                server,
                                other_pos,
                                part_state,
                                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                            );
                        }
                    }
                }
            }
            // Cancel the underlying stonecutter template menu on server; client opens our ModScreen.
            *event.cancellation_result = InteractionResult::Success;
            event.cancelled = true;
            Flow::Cancel
        }
    }
}

// ============================================================================
// 3. Client Gun Smith Table GUI (`ModScreen`)
// ============================================================================

struct GuiState {
    category: Category,
    selected_in_cat: usize,
    scroll: usize,
    /// Feedback banner: (message, color_argb, until_s)
    feedback: Option<(&'static str, u32, f64)>,
}

static GUI: LazyLock<Mutex<GuiState>> = LazyLock::new(|| {
    Mutex::new(GuiState {
        category: Category::Rifles,
        selected_in_cat: 0,
        scroll: 0,
        feedback: None,
    })
});

fn gui_state() -> std::sync::MutexGuard<'static, GuiState> {
    GUI.lock().unwrap_or_else(|e| e.into_inner())
}

fn open_gui(client: &mut dyn ClientHost) {
    {
        let mut st = gui_state();
        st.feedback = None;
    }
    let _ = client.mod_screen_open(MOD_ID);
}

fn recipes_in(cat: Category) -> Vec<(usize, &'static BenchRecipe)> {
    RECIPES
        .iter()
        .enumerate()
        .filter(|(_, r)| r.category == cat)
        .collect()
}

fn find_ammo_recipe(ammo_id: &str) -> Option<(usize, &'static BenchRecipe)> {
    recipes_in(Category::Ammo)
        .into_iter()
        .enumerate()
        .find_map(|(idx_in_cat, (_, r))| (r.item_id == ammo_id).then_some((idx_in_cat, r)))
}

struct Layout {
    px: f32,
    py: f32,
    pw: f32,
    ph: f32,
    tab_y: f32,
    tab_h: f32,
    list_x: f32,
    list_y: f32,
    list_w: f32,
    list_h: f32,
    row_h: f32,
    visible_rows: usize,
    det_x: f32,
    det_y: f32,
    det_w: f32,
    det_h: f32,
    ammo_rect: [f32; 4],
    craft_rect: [f32; 4],
    close_rect: [f32; 4],
}

fn compute_layout(sw: f32, sh: f32) -> Layout {
    let pw = 408.0f32.min((sw - 16.0).max(260.0));
    let ph = 256.0f32.min((sh - 16.0).max(180.0));
    let px = ((sw - pw) * 0.5).floor();
    let py = ((sh - ph) * 0.5).floor();
    let header_h = 20.0;
    let tab_y = py + header_h + 3.0;
    let tab_h = 16.0;
    let body_y = tab_y + tab_h + 5.0;
    let body_h = (py + ph - body_y - 6.0).max(80.0);
    let list_x = px + 6.0;
    let list_w = (pw * 0.43).floor();
    let row_h = 22.0;
    let visible_rows = ((body_h - 4.0) / row_h).floor().max(1.0) as usize;
    let det_x = list_x + list_w + 6.0;
    let det_w = (px + pw - det_x - 6.0).max(100.0);
    let ammo_rect = [det_x + 6.0, body_y + 73.0, det_w - 12.0, 18.0];
    let btn_w = (det_w - 16.0).clamp(90.0, 140.0);
    let btn_h = 20.0;
    let craft_rect = [
        det_x + ((det_w - btn_w) * 0.5).floor(),
        body_y + body_h - btn_h - 4.0,
        btn_w,
        btn_h,
    ];
    let close_rect = [px + pw - 18.0, py + 3.0, 14.0, 14.0];
    Layout {
        px,
        py,
        pw,
        ph,
        tab_y,
        tab_h,
        list_x,
        list_y: body_y,
        list_w,
        list_h: body_h,
        row_h,
        visible_rows,
        det_x,
        det_y: body_y,
        det_w,
        det_h: body_h,
        ammo_rect,
        craft_rect,
        close_rect,
    }
}

fn hit_rect(m: [f32; 2], r: [f32; 4]) -> bool {
    m[0] >= r[0] && m[0] < r[0] + r[2] && m[1] >= r[1] && m[1] < r[1] + r[3]
}

fn draw_box(draw: &mut dyn DrawContext, r: [f32; 4], fill: u32, border: u32) {
    draw.fill(r, fill);
    draw.fill([r[0], r[1], r[2], 1.0], border);
    draw.fill([r[0], r[1] + r[3] - 1.0, r[2], 1.0], border);
    draw.fill([r[0], r[1], 1.0, r[3]], border);
    draw.fill([r[0] + r[2] - 1.0, r[1], 1.0, r[3]], border);
}

fn truncate_to_width(draw: &dyn DrawContext, s: &str, max_w: f32) -> String {
    if draw.text_width(s) <= max_w {
        return s.to_owned();
    }
    let mut out = String::new();
    for ch in s.chars() {
        let mut cand = out.clone();
        cand.push(ch);
        cand.push_str("..");
        if draw.text_width(&cand) > max_w {
            break;
        }
        out.push(ch);
    }
    out.push_str("..");
    out
}

fn resolve_item_key(host: &dyn Host, id: &str) -> Option<ItemKey> {
    Identifier::parse(id).ok().and_then(|ident| host.item_key(&ident))
}

fn inv_counts(host: &dyn ClientHost) -> (Vec<(String, u32)>, bool) {
    let Some(player) = host.local_player() else {
        return (Vec::new(), false);
    };
    let creative = player.is_creative(host) == Some(true);
    let items: Vec<(String, u32)> = player
        .inventory(host)
        .unwrap_or_default()
        .into_iter()
        .map(|s| (s.item().id(host), s.count()))
        .collect();
    (items, creative)
}

fn count_matching(items: &[(String, u32)], ing: super::bench_recipes::Ing) -> u32 {
    items
        .iter()
        .filter(|(id, _)| ing.matches(id))
        .map(|(_, c)| *c)
        .sum()
}

fn can_craft(items: &[(String, u32)], creative: bool, recipe: &BenchRecipe) -> bool {
    if creative {
        return true;
    }
    recipe
        .materials
        .iter()
        .all(|&(ing, need)| count_matching(items, ing) >= need)
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if host.mod_screen() != Some(MOD_ID) {
        return;
    }
    let draw = &mut *event.draw;
    let [sw, sh] = draw.size();
    let m = event.screen.mouse;
    let lay = compute_layout(sw, sh);

    let (inv, creative) = inv_counts(host);
    let now = now_s();

    let (cat, sel_idx, scroll, feedback) = {
        let mut st = gui_state();
        if st.feedback.is_some_and(|(_, _, until)| now >= until) {
            st.feedback = None;
        }
        (st.category, st.selected_in_cat, st.scroll, st.feedback)
    };
    let list = recipes_in(cat);
    let sel_idx = sel_idx.min(list.len().saturating_sub(1));
    let max_scroll = list.len().saturating_sub(lay.visible_rows);
    let scroll = scroll.min(max_scroll);

    // 1. Backdrop & main frame
    draw.fill([0.0, 0.0, sw, sh], 0x99000000);
    draw_box(draw, [lay.px, lay.py, lay.pw, lay.ph], 0xF0171A21, 0xFF3E4654);

    // 2. Header bar
    draw.fill([lay.px + 1.0, lay.py + 1.0, lay.pw - 2.0, 19.0], 0xFF0E1117);
    draw.fill([lay.px + 1.0, lay.py + 19.0, lay.pw - 2.0, 1.0], 0xFFD99B26);
    draw.text(
        "BANCADA DE ARMAS ELITE X",
        [lay.px + 8.0, lay.py + 6.0],
        0xFFF2C94C,
        true,
    );
    if creative {
        let tag = "[CRIATIVO]";
        let tw = draw.text_width(tag);
        draw.text(tag, [lay.close_rect[0] - tw - 8.0, lay.py + 6.0], 0xFF6FCF97, true);
    }
    let close_hov = hit_rect(m, lay.close_rect);
    draw_box(
        draw,
        lay.close_rect,
        if close_hov { 0xFFB83232 } else { 0xFF2B313C },
        0xFF555E6E,
    );
    draw.text("X", [lay.close_rect[0] + 4.0, lay.close_rect[1] + 3.0], 0xFFFFFFFF, true);

    // 3. Category tabs
    let tabs = Category::ALL;
    let tab_gap = 2.0;
    let usable_w = lay.pw - 12.0 - tab_gap * (tabs.len() as f32 - 1.0);
    let tab_w = (usable_w / tabs.len() as f32).floor();
    for (i, &c) in tabs.iter().enumerate() {
        let tx = lay.px + 6.0 + (i as f32) * (tab_w + tab_gap);
        let rect = [tx, lay.tab_y, tab_w, lay.tab_h];
        let active = c == cat;
        let hov = hit_rect(m, rect);
        let bg = if active {
            0xFFD99B26
        } else if hov {
            0xFF2D3440
        } else {
            0xFF20252E
        };
        let border = if active { 0xFFFFD166 } else { 0xFF39414E };
        draw_box(draw, rect, bg, border);
        let lbl = truncate_to_width(draw, c.label(), tab_w - 4.0);
        let lw = draw.text_width(&lbl);
        let tc = if active { 0xFF111317 } else { 0xFFD8DEE9 };
        draw.text(&lbl, [tx + (tab_w - lw) * 0.5, lay.tab_y + 4.0], tc, !active);
    }

    // 4. Left scrollable recipe list
    draw_box(
        draw,
        [lay.list_x, lay.list_y, lay.list_w, lay.list_h],
        0xFF11141B,
        0xFF2F3642,
    );
    let end = (scroll + lay.visible_rows).min(list.len());
    for (vis_i, &(_, recipe)) in list[scroll..end].iter().enumerate() {
        let idx = scroll + vis_i;
        let ry = lay.list_y + 2.0 + (vis_i as f32) * lay.row_h;
        let row_rect = [lay.list_x + 2.0, ry, lay.list_w - 8.0, lay.row_h - 1.0];
        let is_sel = idx == sel_idx;
        let is_hov = hit_rect(m, row_rect);
        let craftable = can_craft(&inv, creative, recipe);
        let bg = if is_sel {
            0xFF2A3242
        } else if is_hov {
            0xFF1E2430
        } else {
            0xFF151922
        };
        let border = if is_sel { 0xFFD99B26 } else { 0xFF222834 };
        draw_box(draw, row_rect, bg, border);
        // Craftable accent strip on left edge
        draw.fill(
            [row_rect[0] + 1.0, row_rect[1] + 2.0, 2.0, row_rect[3] - 4.0],
            if craftable { 0xFF4CAF50 } else { 0xFF4A4E59 },
        );
        if let Some(key) = resolve_item_key(host, recipe.item_id) {
            draw.item(key, [row_rect[0] + 5.0, row_rect[1] + 2.0], 16.0);
        }
        let count_txt = if recipe.count > 1 {
            format!("x{}", recipe.count)
        } else {
            String::new()
        };
        let count_w = if count_txt.is_empty() {
            0.0
        } else {
            draw.text_width(&count_txt) + 4.0
        };
        let max_name_w = (row_rect[2] - 28.0 - count_w).max(20.0);
        let label = truncate_to_width(draw, recipe.name, max_name_w);
        draw.text(
            &label,
            [row_rect[0] + 24.0, row_rect[1] + 6.0],
            if is_sel { 0xFFFFE082 } else { 0xFFE5E9F0 },
            true,
        );
        if !count_txt.is_empty() {
            draw.text(
                &count_txt,
                [row_rect[0] + row_rect[2] - count_w + 1.0, row_rect[1] + 6.0],
                0xFF9AA5B8,
                true,
            );
        }
    }
    // Scrollbar thumb
    if list.len() > lay.visible_rows {
        let sb_x = lay.list_x + lay.list_w - 5.0;
        let sb_y = lay.list_y + 2.0;
        let sb_h = lay.list_h - 4.0;
        draw.fill([sb_x, sb_y, 3.0, sb_h], 0xFF1F242E);
        let thumb_h = ((lay.visible_rows as f32 / list.len() as f32) * sb_h).max(16.0);
        let thumb_y = sb_y + (scroll as f32 / max_scroll.max(1) as f32) * (sb_h - thumb_h);
        draw.fill([sb_x, thumb_y, 3.0, thumb_h], 0xFFD99B26);
    }

    // 5. Right detail & crafting panel
    draw_box(
        draw,
        [lay.det_x, lay.det_y, lay.det_w, lay.det_h],
        0xFF131720,
        0xFF2F3642,
    );
    if let Some(&(_, recipe)) = list.get(sel_idx) {
        // Selected item header + 32x32 icon
        let icon_box = [lay.det_x + 6.0, lay.det_y + 6.0, 36.0, 36.0];
        draw_box(draw, icon_box, 0xFF1D2330, 0xFF424B5B);
        if let Some(key) = resolve_item_key(host, recipe.item_id) {
            draw.item(key, [icon_box[0] + 2.0, icon_box[1] + 2.0], 32.0);
        }
        let info_x = icon_box[0] + 42.0;
        let info_w = (lay.det_x + lay.det_w - info_x - 6.0).max(40.0);
        let title = truncate_to_width(draw, recipe.name, info_w);
        draw.text(&title, [info_x, lay.det_y + 8.0], 0xFFFFFFFF, true);
        let sub = format!("{}  |  Produz: {}x", recipe.category.label(), recipe.count);
        draw.text(&sub, [info_x, lay.det_y + 20.0], 0xFF9AA5B8, true);

        let mut cur_y = icon_box[1] + 39.0;

        // Weapon stats box + clickable ammo indicator if this recipe produces a gun in `catalog()`
        if let Some(gun) = catalog().get(recipe.item_id) {
            let stats_rect = [lay.det_x + 6.0, cur_y, lay.det_w - 12.0, 25.0];
            draw_box(draw, stats_rect, 0xFF181D28, 0xFF2D3545);
            let dmg = gun.data.damage_at(10.0) * super::server::DAMAGE_MULTIPLIER;
            let rpm = gun.data.rpm;
            let mag = gun.data.ammo_amount;
            let modes: Vec<&str> = gun
                .data
                .fire_modes
                .iter()
                .map(|m| match m {
                    FireMode::Semi => "SEMI",
                    FireMode::Auto => "AUTO",
                    FireMode::Burst => "RAJ",
                })
                .collect();
            let col2_x = stats_rect[0] + (stats_rect[2] * 0.50).floor();
            draw.text(
                &format!("Dano: {:.1}", dmg),
                [stats_rect[0] + 5.0, stats_rect[1] + 3.0],
                0xFFFFB74D,
                true,
            );
            draw.text(
                &format!("RPM: {}", rpm),
                [col2_x, stats_rect[1] + 3.0],
                0xFF81D4FA,
                true,
            );
            draw.text(
                &format!("Pente: {}", mag),
                [stats_rect[0] + 5.0, stats_rect[1] + 14.0],
                0xFFA5D6A7,
                true,
            );
            let m_txt = truncate_to_width(draw, &modes.join("/"), stats_rect[2] * 0.48);
            draw.text(&m_txt, [col2_x, stats_rect[1] + 14.0], 0xFFD8DEE9, true);

            // Ammo indicator bar (click to jump directly to this ammo's craft recipe!)
            let ammo_hov = hit_rect(m, lay.ammo_rect);
            draw_box(
                draw,
                lay.ammo_rect,
                if ammo_hov { 0xFF252D3D } else { 0xFF191F2C },
                if ammo_hov { 0xFFD99B26 } else { 0xFF344055 },
            );
            if let Some(akey) = resolve_item_key(host, &gun.ammo_item) {
                draw.item(akey, [lay.ammo_rect[0] + 3.0, lay.ammo_rect[1] + 2.0], 14.0);
            }
            let ammo_name = find_ammo_recipe(&gun.ammo_item)
                .map(|(_, r)| r.name)
                .unwrap_or_else(|| {
                    gun.ammo_item
                        .strip_prefix("elitex:")
                        .unwrap_or(&gun.ammo_item)
                });
            let ammo_have: u32 = inv
                .iter()
                .filter(|(id, _)| id == &gun.ammo_item)
                .map(|(_, c)| *c)
                .sum();
            let right_tag = if ammo_hov {
                "Craftar >".to_owned()
            } else {
                format!("({ammo_have})")
            };
            let rt_w = draw.text_width(&right_tag);
            let ammo_max_w = (lay.ammo_rect[2] - 24.0 - rt_w - 6.0).max(24.0);
            let ammo_lbl = truncate_to_width(draw, &format!("Mun.: {ammo_name}"), ammo_max_w);
            draw.text(
                &ammo_lbl,
                [lay.ammo_rect[0] + 20.0, lay.ammo_rect[1] + 5.0],
                if ammo_hov { 0xFFFFE082 } else { 0xFFE5E9F0 },
                true,
            );
            draw.text(
                &right_tag,
                [
                    lay.ammo_rect[0] + lay.ammo_rect[2] - rt_w - 5.0,
                    lay.ammo_rect[1] + 5.0,
                ],
                if ammo_hov {
                    0xFFFFD166
                } else if ammo_have > 0 {
                    0xFF66BB6A
                } else {
                    0xFF9AA5B8
                },
                true,
            );
            cur_y = lay.ammo_rect[1] + lay.ammo_rect[3] + 4.0;
        }

        // Materials list (switches to 2 columns when > 4 materials so all 8 fit cleanly)
        draw.text("Materiais:", [lay.det_x + 8.0, cur_y], 0xFFD99B26, true);
        cur_y += 10.0;

        let max_mat_y = lay.craft_rect[1] - 12.0;
        let row_step = 15.0f32;
        let two_cols = (recipe.materials.len() as f32) * row_step > (max_mat_y - cur_y + 1.0);
        if two_cols {
            let col_gap = 6.0;
            let col_w = ((lay.det_w - 16.0 - col_gap) * 0.5).floor();
            for (idx, &(ing, need)) in recipe.materials.iter().enumerate() {
                let col = (idx % 2) as f32;
                let row = (idx / 2) as f32;
                let cell_x = lay.det_x + 8.0 + col * (col_w + col_gap);
                let cell_y = cur_y + row * row_step;
                if cell_y + 14.0 > max_mat_y {
                    break;
                }
                let have = count_matching(&inv, ing);
                let ok = creative || have >= need;
                if let Some(key) = resolve_item_key(host, ing.icon_item()) {
                    draw.item(key, [cell_x, cell_y], 14.0);
                }
                let cnt_str = if creative {
                    format!("∞/{need}")
                } else {
                    format!("{have}/{need}")
                };
                let cnt_w = draw.text_width(&cnt_str);
                let name_w = col_w - 18.0 - cnt_w;
                if name_w >= 14.0 {
                    let ing_name = truncate_to_width(draw, ing.label(), name_w);
                    draw.text(&ing_name, [cell_x + 16.0, cell_y + 3.0], 0xFFD8DEE9, true);
                }
                draw.text(
                    &cnt_str,
                    [cell_x + col_w - cnt_w, cell_y + 3.0],
                    if ok { 0xFF66BB6A } else { 0xFFEF5350 },
                    true,
                );
            }
        } else {
            for &(ing, need) in recipe.materials {
                if cur_y + 14.0 > max_mat_y {
                    break;
                }
                let have = count_matching(&inv, ing);
                let ok = creative || have >= need;
                if let Some(key) = resolve_item_key(host, ing.icon_item()) {
                    draw.item(key, [lay.det_x + 8.0, cur_y], 14.0);
                }
                let cnt_str = if creative {
                    format!("∞/{need}")
                } else {
                    format!("{have}/{need}")
                };
                let cnt_w = draw.text_width(&cnt_str);
                let name_w = (lay.det_w - 36.0 - cnt_w).max(20.0);
                let ing_name = truncate_to_width(draw, ing.label(), name_w);
                draw.text(&ing_name, [lay.det_x + 25.0, cur_y + 3.0], 0xFFD8DEE9, true);
                draw.text(
                    &cnt_str,
                    [lay.det_x + lay.det_w - cnt_w - 8.0, cur_y + 3.0],
                    if ok { 0xFF66BB6A } else { 0xFFEF5350 },
                    true,
                );
                cur_y += row_step;
            }
        }

        // Feedback line right above the craft button
        if let Some((msg, col, _)) = feedback {
            let mw = draw.text_width(msg);
            draw.text(
                msg,
                [
                    lay.det_x + (lay.det_w - mw) * 0.5,
                    lay.craft_rect[1] - 11.0,
                ],
                col,
                true,
            );
        }

        // Craft button
        let craftable = can_craft(&inv, creative, recipe);
        let btn_hov = hit_rect(m, lay.craft_rect);
        let (bg, border, tc) = if craftable {
            if btn_hov {
                (0xFF388E3C, 0xFF81C784, 0xFFFFFFFF)
            } else {
                (0xFF2E7D32, 0xFF66BB6A, 0xFFFFFFFF)
            }
        } else {
            (0xFF282D37, 0xFF3E4554, 0xFF7B8496)
        };
        draw_box(draw, lay.craft_rect, bg, border);
        let label = "FABRICAR";
        let lw = draw.text_width(label);
        draw.text(
            label,
            [
                lay.craft_rect[0] + (lay.craft_rect[2] - lw) * 0.5,
                lay.craft_rect[1] + 6.0,
            ],
            tc,
            true,
        );
    }
}

pub fn screen_mouse_pressed(
    host: &dyn ClientHost,
    event: &mut ScreenMouseButtonPressedPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some(MOD_ID) || event.button != 0 {
        return Flow::Continue;
    }
    let m = event.screen.mouse;
    // `screen.rect` holds full window dimensions for a ModScreen.
    let [_, _, sw, sh] = event.screen.rect;
    let lay = compute_layout(sw, sh);

    // Close button (ModScreen closes on Escape; also let clicking outside or X close it cleanly)
    if hit_rect(m, lay.close_rect) {
        // Trigger close on next frame via pending flag (ClientHost is shared ref here).
        PENDING_CLOSE.store(true, std::sync::atomic::Ordering::Relaxed);
        event.cancelled = true;
        return Flow::Cancel;
    }

    // Category tabs
    let tabs = Category::ALL;
    let tab_gap = 2.0;
    let usable_w = lay.pw - 12.0 - tab_gap * (tabs.len() as f32 - 1.0);
    let tab_w = (usable_w / tabs.len() as f32).floor();
    for (i, &c) in tabs.iter().enumerate() {
        let tx = lay.px + 6.0 + (i as f32) * (tab_w + tab_gap);
        let rect = [tx, lay.tab_y, tab_w, lay.tab_h];
        if hit_rect(m, rect) {
            let mut st = gui_state();
            if st.category != c {
                st.category = c;
                st.selected_in_cat = 0;
                st.scroll = 0;
                st.feedback = None;
            }
            host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click"), 0);
            event.cancelled = true;
            return Flow::Cancel;
        }
    }

    // Recipe list row selection
    let (cat, sel_idx, scroll) = {
        let st = gui_state();
        (st.category, st.selected_in_cat, st.scroll)
    };
    let list = recipes_in(cat);
    let max_scroll = list.len().saturating_sub(lay.visible_rows);
    let scroll = scroll.min(max_scroll);
    let end = (scroll + lay.visible_rows).min(list.len());
    for vis_i in 0..(end - scroll) {
        let ry = lay.list_y + 2.0 + (vis_i as f32) * lay.row_h;
        let row_rect = [lay.list_x + 2.0, ry, lay.list_w - 8.0, lay.row_h - 1.0];
        if hit_rect(m, row_rect) {
            let mut st = gui_state();
            st.selected_in_cat = scroll + vis_i;
            st.feedback = None;
            host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click"), 0);
            event.cancelled = true;
            return Flow::Cancel;
        }
    }

    // Clickable ammo indicator on weapon recipes -> jumps straight to that ammo's recipe!
    if hit_rect(m, lay.ammo_rect) {
        let sel_idx = sel_idx.min(list.len().saturating_sub(1));
        if let Some(&(_, recipe)) = list.get(sel_idx) {
            if let Some(gun) = catalog().get(recipe.item_id) {
                if let Some((ammo_idx_in_cat, _)) = find_ammo_recipe(&gun.ammo_item) {
                    let mut st = gui_state();
                    st.category = Category::Ammo;
                    st.selected_in_cat = ammo_idx_in_cat;
                    st.scroll = ammo_idx_in_cat.saturating_sub(lay.visible_rows / 2);
                    st.feedback = None;
                    host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click"), 0);
                    event.cancelled = true;
                    return Flow::Cancel;
                }
            }
        }
    }

    // Craft button
    if hit_rect(m, lay.craft_rect) {
        let sel_idx = sel_idx.min(list.len().saturating_sub(1));
        if let Some(&(global_idx, recipe)) = list.get(sel_idx) {
            let (inv, creative) = inv_counts(host);
            if can_craft(&inv, creative, recipe) {
                PENDING_CRAFT
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(global_idx as u16);
                host.play_local_sound(&SoundPlay::ui("minecraft:ui.stonecutter.take_result"), 0);
                let mut st = gui_state();
                st.feedback = Some(("Fabricado com sucesso!", 0xFF66BB6A, now_s() + 2.0));
            } else {
                host.play_local_sound(&SoundPlay::ui("minecraft:block.note_block.bass"), 0);
                let mut st = gui_state();
                st.feedback = Some(("Faltam materiais!", 0xFFEF5350, now_s() + 2.0));
            }
        }
        event.cancelled = true;
        return Flow::Cancel;
    }

    event.cancelled = true;
    Flow::Cancel
}

pub fn screen_mouse_scrolled(
    host: &dyn ClientHost,
    event: &mut ScreenMouseScrolledPreEvent<'_>,
) -> Flow {
    if host.mod_screen() != Some(MOD_ID) {
        return Flow::Continue;
    }
    let dy = event.scroll[1];
    if dy.abs() > 1e-4 {
        let [_, _, sw, sh] = event.screen.rect;
        let lay = compute_layout(sw, sh);
        let mut st = gui_state();
        let total = recipes_in(st.category).len();
        let max_scroll = total.saturating_sub(lay.visible_rows);
        if dy > 0.0 {
            st.scroll = st.scroll.saturating_sub(1);
        } else {
            st.scroll = (st.scroll + 1).min(max_scroll);
        }
    }
    event.cancelled = true;
    Flow::Cancel
}

static PENDING_CLOSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PENDING_CRAFT: LazyLock<Mutex<Vec<u16>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// Called from `render_frame_pre` (where `&mut dyn ClientHost` is available) to honor the `[X]`
/// button and dispatch queued craft packets to the server.
pub fn poll_client(host: &mut dyn ClientHost) {
    if PENDING_CLOSE.swap(false, std::sync::atomic::Ordering::Relaxed)
        && host.mod_screen() == Some(MOD_ID)
    {
        host.mod_screen_close(MOD_ID);
    }
    let pending: Vec<u16> = {
        let mut g = PENDING_CRAFT.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *g)
    };
    if !pending.is_empty() {
        if let Some(ch) = net::channels() {
            for recipe_idx in pending {
                let _ = ch.craft_bench.send(host, &CraftBench { recipe_idx });
            }
        }
    }
}

// ============================================================================
// 4. Authoritative Server Crafting
// ============================================================================

pub fn craft_on_server(host: &mut dyn ServerHost, player: PlayerRef, recipe_idx: u16) {
    let Some(recipe) = RECIPES.get(recipe_idx as usize) else {
        return;
    };
    let Some(out_key) = resolve_item_key(host, recipe.item_id) else {
        crate::elog!("craft_on_server: unknown item key {}", recipe.item_id);
        return;
    };
    if recipe.count == 0 {
        return;
    }

    let creative = player.is_creative(host) == Some(true);
    if !creative {
        let slots = player.inventory_slots(host).unwrap_or_default();
        // Verify all materials exist first (atomic check).
        let mut working: Vec<(u32, String, ItemStack, u32)> = slots
            .into_iter()
            .map(|(slot, st)| {
                let id = st.item().id(host);
                let cnt = st.count();
                (slot, id, st, cnt)
            })
            .collect();

        for &(ing, need) in recipe.materials {
            let mut rem = need;
            for entry in &mut working {
                if rem == 0 {
                    break;
                }
                if entry.3 > 0 && ing.matches(&entry.1) {
                    let take = entry.3.min(rem);
                    entry.3 -= take;
                    rem -= take;
                }
            }
            if rem > 0 {
                return;
            }
        }

        // Apply consumed counts back to player's inventory.
        for (slot, _, orig_stack, left) in working {
            let orig_cnt = orig_stack.count();
            if left < orig_cnt {
                let spent = orig_cnt - left;
                let rest = orig_stack.shrink(spent);
                if let Err(e) = player.set_inventory_slot(host, slot, rest) {
                    crate::elog!("craft_on_server: could not update slot {slot}: {e:?}");
                }
            }
        }
    }

    // Split output into legal stack sizes (<= 64, or 1 for firearms) so recipes like 78x ammo
    // never exceed item registry max_stack_size.
    let gun_entry = catalog().get(recipe.item_id);
    let max_per_stack = if gun_entry.is_some() { 1 } else { 64 };
    let mut rem_out = recipe.count;
    while rem_out > 0 {
        let chunk = rem_out.min(max_per_stack);
        rem_out -= chunk;
        let Some(mut out_stack) = ItemStack::new(out_key, chunk) else {
            break;
        };
        if let Some(gun) = gun_entry {
            let gs = GunStack::empty(&gun.data);
            stack_nbt::write(&mut out_stack, gun, &gs);
        }
        if let Err(e) = player.give_stack(host, out_stack) {
            crate::elog!("craft_on_server: could not give {}: {e:?}", recipe.item_id);
            return;
        }
    }

    if let (Some(level), Some(at)) = (player.level(host), player.entity().eye_position(host)) {
        level.play_sound(
            host,
            "minecraft:ui.stonecutter.take_result",
            at,
            SoundSource::Players,
            0.9,
            1.0,
        );
    }
}
