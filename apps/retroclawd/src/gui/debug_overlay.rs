use bevy::prelude::*;

use super::overlay_state::{INTERVAL, OverlayStateRes, overlay_text};
use crate::emu_thread::DebugSnapshotHandle;

/// Snapshot of the emu thread's machine state (halted flag + registers),
/// written every tick by `emu_thread::tick` -- `update_debug_overlay`
/// reads this instead of the machine directly, since the machine now
/// lives only on the emu thread, not in this ECS world.
#[derive(Resource)]
pub(crate) struct DebugSnapshotRes(pub(crate) DebugSnapshotHandle);

/// Marks the single UI text entity `update_debug_overlay` rewrites.
#[derive(Component)]
pub(crate) struct DebugOverlayText;

/// Spawns the debug overlay's single text entity: a `Node` positioned
/// absolutely in the top-left corner (independent of the sprite/camera, so
/// it doesn't scale or move with the emulated screen) with a translucent
/// black background so the video output stays visible through it.
/// `update_debug_overlay` fills in the actual text -- starts empty so
/// nothing flashes on screen for one frame before the first tick.
pub(crate) fn setup_debug_overlay(mut commands: Commands) {
    commands.spawn((
        DebugOverlayText,
        Visibility::Hidden,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(14.0),
            ..default()
        },
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.9)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(6.0),
            left: Val::Px(6.0),
            padding: UiRect::all(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.5)),
    ));
}

/// Rewrites the overlay every `INTERVAL`. The system itself
/// runs once per rendered Bevy frame, so the interval's frame count divided
/// by real elapsed time is the GUI frame rate regardless of emulated machine
/// or CPU family.
// Bevy system parameters, one per resource/query the system reads.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_debug_overlay(
    time: Res<Time>,
    snapshot: Res<DebugSnapshotRes>,
    state: Res<OverlayStateRes>,
    mut timer: Local<Option<Timer>>,
    mut rendered_frames: Local<u32>,
    mut frame_time: Local<f64>,
    mut was_visible: Local<bool>,
    mut text: Query<(&mut Text, &mut Visibility), With<DebugOverlayText>>,
) {
    let Ok((mut text, mut visibility)) = text.single_mut() else {
        return;
    };
    *visibility = if state.visible {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if !state.visible {
        *was_visible = false;
        return;
    }
    // Refresh at once when the overlay has just been switched on, instead of
    // showing an empty box until the next 500ms tick.
    let just_shown = !*was_visible;
    *was_visible = true;

    *rendered_frames = rendered_frames.saturating_add(1);
    *frame_time += time.delta().as_secs_f64();

    let timer =
        timer.get_or_insert_with(|| Timer::new(INTERVAL, TimerMode::Repeating));
    timer.tick(time.delta());
    if !timer.just_finished() && !just_shown {
        return;
    }

    let fps = if *frame_time > 0.0 {
        f64::from(*rendered_frames) / *frame_time
    } else {
        0.0
    };
    *rendered_frames = 0;
    *frame_time = 0.0;

    let snapshot = snapshot.0.lock().unwrap();
    text.0 = overlay_text(&state, &snapshot, fps);
}
