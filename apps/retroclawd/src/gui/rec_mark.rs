//! The "REC" mark shown at the top of the window while it is being recorded. It is drawn over the picture, so it is not
//! part of the recording.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::prelude::*;

#[derive(Resource)]
pub(crate) struct RecordingRes(pub(crate) Arc<AtomicBool>);

#[derive(Component)]
pub(crate) struct RecMark;

pub(crate) fn setup_rec_mark(mut commands: Commands) {
    commands
        .spawn((
            RecMark,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(10.0),
                right: Val::Px(10.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                column_gap: Val::Px(8.0),
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.65)),
        ))
        .with_children(|mark| {
            mark.spawn((
                Node {
                    width: Val::Px(12.0),
                    height: Val::Px(12.0),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor(Color::srgb(0.9, 0.1, 0.1)),
            ));
            mark.spawn((
                Text::new("REC"),
                TextFont {
                    font_size: FontSize::Px(16.0),
                    ..default()
                },
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
            ));
        });
}

pub(crate) fn update_rec_mark(
    recording: Res<RecordingRes>,
    mut mark: Query<&mut Visibility, With<RecMark>>,
) {
    let wanted = if recording.0.load(Ordering::Relaxed) {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut mark {
        visibility.set_if_neq(wanted);
    }
}
