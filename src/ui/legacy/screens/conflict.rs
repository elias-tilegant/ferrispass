//! Conflict-resolution overlay. Reads `SyncStatus::Conflict(state)` and
//! renders one side-by-side column pair per `EntryConflict`. The user
//! picks Local or Remote per entry; "Apply resolution" sends the merged
//! file back to SharePoint.
//!
//! The same screen asks about a vault whose file another program has changed
//! ([`render_file`]). Only the words differ, see [`Words`]: nothing there is
//! remote.
//!
//! Bottom-of-screen affordances stay sticky (sticky footer pattern from
//! AddEntry) so even with many conflicts the Apply button is always
//! reachable.

use std::{borrow::Cow, sync::Arc};

use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    px,
};
use gpui_component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};

use crate::app::SyncStatus;
use crate::keepass::merge::{
    ConflictKind, ConflictReport, EntryConflict, EntryView, FieldDiff, FieldName, GroupConflict,
    MetadataConflict, Resolutions, Side,
    words::{hidden, steps, top_level},
};
use crate::ui::app_shell::AppShell;
use crate::ui::icons::AppIcon;
use crate::ui::palette;
use crate::ui::widgets::atoms::{ChipTone, MOST_ROWS, chip, joined, line, paragraphs, plural};
use crate::ui::widgets::interaction::Interaction as _;
use crate::{tp, tr};

pub fn render(shell: &AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    #[cfg(test)]
    super::drawn::note("conflict");
    // The conflict overlay outlives the `Conflict(state)` sync-status it
    // was opened for: clicking "Apply resolution" flips the status to
    // `Syncing` while the merged file is being uploaded (~500 ms KDF +
    // network), and a non-412 upload error parks it in `Failed(_)`. We
    // need a real screen for each of those - rendering an empty
    // background was the source of the "white screen after Apply" bug.
    match shell.state().read(cx).sync_status() {
        SyncStatus::Conflict(state) => {
            let snapshot = ConflictSnapshot::of(&state.report, &state.picks);
            let words = Words::of_a_sync(&snapshot);
            question(snapshot, words, cx)
        }
        SyncStatus::Syncing => transitional_screen(
            "Applying merged result…",
            "Encrypting and uploading the merged vault. This usually takes \
             a couple of seconds.",
            None,
            cx,
        ),
        SyncStatus::Failed(message) => {
            let msg = message.clone();
            transitional_screen("Could not apply resolution", &msg, Some("Close"), cx)
        }
        SyncStatus::Question { about, .. } => transitional_screen(
            "Could not apply resolution",
            super::sync_settings::question(about),
            Some("Close"),
            cx,
        ),
        // Resolution succeeded but the overlay hasn't been swapped to
        // None yet (single-frame race): show the same chrome as the
        // failed branch but with success copy and a Close affordance,
        // so the user always has a visible way out.
        _ => transitional_screen(
            "Resolution applied",
            "The merged vault is in sync.",
            Some("Close"),
            cx,
        ),
    }
}

/// The question about a file that another program has changed.
pub fn render_file(shell: &AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    #[cfg(test)]
    super::drawn::note("file_conflict");
    let Some(conflict) = shell.state().read(cx).file_conflict() else {
        return div().into_any_element();
    };
    let snapshot = ConflictSnapshot::of(&conflict.report, &conflict.picks);
    let words = Words::of_a_file(&snapshot);
    question(snapshot, words, cx)
}

fn question(snapshot: ConflictSnapshot, words: Words, cx: &mut Context<AppShell>) -> AnyElement {
    let header = header(&words, cx);
    let body = body(snapshot, &words, cx);
    v_flex()
        .size_full()
        .bg(cx.theme().background)
        .child(header)
        .child(body)
        .into_any_element()
}

/// What the screen says and what its last two buttons do, for a conflict with
/// a cloud and for one with the vault's own file.
struct Words {
    about_the_file: bool,
    title: SharedString,
    subtitle: SharedString,
    future_dated: Option<SharedString>,
    all_local: SharedString,
    all_remote: SharedString,
    cancel: SharedString,
    apply: SharedString,
    /// The two columns, and what stands before the time below their titles.
    columns: [(SharedString, SharedString); 2],
    /// On the column that is not picked.
    mark: &'static str,
    keeping: SharedString,
    keep_this: SharedString,
    differs: SharedString,
    same: SharedString,
    settings: SharedString,
    group: SharedString,
    /// That so many conflicts are not on the screen, and what becomes of them.
    left_out: fn(usize) -> SharedString,
    /// That so many fields of one are not.
    fields_left_out: fn(usize) -> SharedString,
}

impl Words {
    fn of_a_sync(snapshot: &ConflictSnapshot) -> Self {
        let report = &snapshot.report;
        let entries = report.conflicts.len();
        let groups = report.group_conflicts.len();
        let mut subjects = Vec::new();
        if entries > 0 {
            subjects.push(plural(entries, "entry", "entries"));
        }
        if groups > 0 {
            subjects.push(plural(groups, "group", "groups"));
        }
        if report.metadata_conflict.is_some() {
            subjects.push("the database settings".to_string());
        }
        let title = match subjects.split_last() {
            None => "Sync conflict".to_string(),
            Some((last, [])) => format!("Sync conflict on {last}"),
            Some((last, rest)) => format!("Sync conflict on {} and {last}", rest.join(", ")),
        };
        let mut subtitle_parts = Vec::new();
        let local_only = report.local_only.len();
        if local_only > 0 {
            subtitle_parts.push(format!("{local_only} local-only auto-merged"));
        }
        let remote_only = report.remote_only.len();
        if remote_only > 0 {
            subtitle_parts.push(format!("{remote_only} remote-only auto-merged"));
        }
        // Not "per entry": a group or the database settings can be the only
        // thing on the screen.
        let subtitle = if subtitle_parts.is_empty() {
            "Pick a version for each. Apply when you're ready.".to_string()
        } else {
            format!("Pick a version for each. {}.", subtitle_parts.join(", "))
        };
        // A timestamp in the future is not drift, it is a claim. Last-write-wins
        // is decided entirely by that number inside the shared file, so anyone
        // who can write the file could have set it to win silently. It buys a
        // prompt instead, and the prompt has to say why.
        let n = report.future_dated.len();
        let future_dated_note = (n > 0).then(|| {
            let subject = if n == 1 { "entry is" } else { "entries are" };
            format!(
                "{n} {subject} dated in the future. A modification time nobody \
                 could have written yet cannot decide anything, so it is asked \
                 here instead."
            )
        });
        Self {
            about_the_file: false,
            title: title.into(),
            subtitle: subtitle.into(),
            future_dated: future_dated_note.map(Into::into),
            all_local: "All local".into(),
            all_remote: "All remote".into(),
            cancel: "Cancel".into(),
            apply: "Apply resolution".into(),
            columns: [
                ("This Mac".into(), "Local · ".into()),
                ("SharePoint".into(), "Remote · ".into()),
            ],
            mark: "☁",
            keeping: "Keeping".into(),
            keep_this: "Keep this".into(),
            differs: "Differs".into(),
            same: "Same".into(),
            settings: "Database settings".into(),
            group: "Group".into(),
            left_out: |count| {
                let left_out = plural(count, "more conflict is", "more conflicts are");
                let text = format!(
                    "{left_out} not shown. The version of this Mac is kept there, unless you \
                     choose \"All remote\"."
                );
                text.into()
            },
            fields_left_out: |count| {
                let left_out = plural(count, "more field", "more fields");
                format!("{left_out} not shown").into()
            },
        }
    }

    fn of_a_file(snapshot: &ConflictSnapshot) -> Self {
        let future_dated = snapshot.report.future_dated.len();
        Self {
            about_the_file: true,
            title: tr!("save.two_versions.title"),
            subtitle: tr!("save.two_versions.subtitle"),
            future_dated: (future_dated > 0)
                .then(|| tp!("save.two_versions.future_dated", future_dated)),
            all_local: tr!("save.two_versions.all_mine"),
            all_remote: tr!("save.two_versions.all_from_the_file"),
            cancel: tr!("save.two_versions.later"),
            apply: tr!("save.two_versions.save"),
            columns: [
                (tr!("save.two_versions.mine"), SharedString::default()),
                (
                    tr!("save.two_versions.in_the_file"),
                    SharedString::default(),
                ),
            ],
            mark: "",
            keeping: tr!("save.two_versions.stays"),
            keep_this: tr!("save.two_versions.keep_this"),
            differs: tr!("save.two_versions.differs"),
            same: tr!("save.two_versions.same"),
            settings: tr!("save.two_versions.settings"),
            group: tr!("save.two_versions.folder"),
            left_out: |count| tp!("save.two_versions.left_out", count),
            fields_left_out: |count| tp!("save.two_versions.fields_left_out", count),
        }
    }
}

impl Words {
    /// Below the title of a column: `device`, and when that side was changed.
    /// Folders and settings come without a time.
    fn below_the_title(&self, device: &str, modified: Option<chrono::NaiveDateTime>) -> String {
        let shown = "%Y-%m-%d %H:%M";
        let modified = match modified {
            // A vault has its times in UTC, and a row below may have one too.
            Some(at) => {
                let at = at.and_utc().with_timezone(&chrono::Local);
                at.format(shown).to_string()
            }
            None if self.about_the_file => String::new(),
            None => "-".into(),
        };
        format!("{device}{modified}")
    }
}

/// Centred status card used while the merged file is being uploaded
/// (`SyncStatus::Syncing`) or after a non-412 failure
/// (`SyncStatus::Failed`). When `close_label` is `Some`, renders a
/// button that closes the overlay back to the vault - the only
/// guaranteed way out of a Failed state.
fn transitional_screen(
    title: &str,
    body: &str,
    close_label: Option<&'static str>,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let title = title.to_string();
    let body = body.to_string();
    let close_button = close_label.map(|label| {
        div()
            .id("conflict-transitional-close")
            .h(px(30.))
            .px(px(14.))
            .rounded(px(6.))
            .bg(palette::blue())
            .border_1()
            .border_color(palette::blue_hover())
            .text_color(palette::panel())
            .text_sm()
            .font_weight(gpui::FontWeight::MEDIUM)
            .flex()
            .items_center()
            .justify_center()
            .child(label)
            .hover_press(palette::blue_hover())
            .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                shell.state().clone().update(cx, |state, cx| {
                    let _ = state.close_overlay(cx);
                });
            }))
    });

    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().background)
        .child(
            v_flex()
                .w(px(420.))
                .gap_3()
                .p_8()
                .rounded(px(12.))
                .bg(palette::panel())
                .border_1()
                .border_color(palette::border())
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(palette::text_muted())
                        .child(body),
                )
                .when_some(close_button, |this, btn| {
                    this.child(h_flex().pt_2().justify_end().child(btn))
                }),
        )
        .into_any_element()
}

fn header(words: &Words, cx: &mut Context<AppShell>) -> AnyElement {
    h_flex()
        .gap_3()
        .items_center()
        .px_6()
        .py_3p5()
        .border_b_1()
        .border_color(palette::border())
        .bg(palette::orange_soft())
        .child(
            div()
                .size(px(32.))
                .rounded(px(7.))
                .bg(palette::panel())
                .border_1()
                .border_color(palette::orange_border())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    gpui_component::Icon::from(AppIcon::Sync)
                        .with_size(gpui_component::Size::Size(px(16.)))
                        .text_color(palette::orange()),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(words.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette::text_muted())
                        .child(words.subtitle.clone()),
                )
                .when_some(words.future_dated.clone(), |this, note| {
                    this.child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(palette::orange())
                            .child(note),
                    )
                }),
        )
        .child(bulk_button(
            "conflict-all-local",
            words.all_local.clone(),
            Side::Local,
            cx,
        ))
        .child(bulk_button(
            "conflict-all-remote",
            words.all_remote.clone(),
            Side::Remote,
            cx,
        ))
        .child(cancel_button(words, cx))
        .child(apply_button(words, cx))
        .into_any_element()
}

fn body(snapshot: ConflictSnapshot, words: &Words, cx: &mut Context<AppShell>) -> AnyElement {
    let report = &snapshot.report;
    if report.conflicts.is_empty()
        && report.group_conflicts.is_empty()
        && report.metadata_conflict.is_none()
    {
        // Edge case: report is non-empty (remote_only > 0) but no per-entry
        // conflicts. Just show a "ready to merge" prompt + the auto-merge
        // counts. User clicks Apply to commit.
        return div()
            .flex_1()
            .min_h(px(0.))
            .p_8()
            .child(
                div()
                    .p_6()
                    .rounded(px(10.))
                    .bg(palette::sidebar())
                    .border_1()
                    .border_color(palette::border())
                    .text_sm()
                    .text_color(palette::text())
                    .child("Nothing left to decide. Click Apply to push the auto-merged result."),
            )
            .into_any_element();
    }

    let mut col = v_flex()
        .id("conflict-scroll")
        .flex_1()
        .min_h(px(0.))
        .overflow_y_scroll()
        .gap_5()
        .p_6();

    // Widest scope first: the database settings frame the whole file, a
    // group decides where entries live and what they are called, and only
    // then does an entry row read the way the user expects.
    let mut room = Room::default();
    if let Some(conflict) = &report.metadata_conflict {
        let pick = snapshot.picks.metadata.unwrap_or(Side::Local);
        col = col.child(metadata_conflict_block(
            conflict, pick, &mut room, words, cx,
        ));
    }
    let mut shown = 0;
    for conflict in &report.group_conflicts {
        if room.is_used_up() {
            break;
        }
        let pick = snapshot.picks.groups.get(&conflict.id);
        let pick = pick.copied().unwrap_or(Side::Local);
        col = col.child(group_conflict_block(conflict, pick, &mut room, words, cx));
        shown += 1;
    }
    for conflict in &report.conflicts {
        if room.is_used_up() {
            break;
        }
        let pick = snapshot.picks.entries.get(&conflict.id);
        let pick = pick.copied().unwrap_or(Side::Local);
        col = col.child(conflict_block(conflict, pick, &mut room, words, cx));
        shown += 1;
    }
    let left_out = report.group_conflicts.len() + report.conflicts.len() - shown;
    if left_out > 0 {
        col = col.child(
            div()
                .text_sm()
                .text_color(palette::text_muted())
                .child((words.left_out)(left_out)),
        );
    }

    col.into_any_element()
}

/// How much the screen still has room for. All of it is laid out, also what is
/// scrolled away, and a small file can make a hundred thousand conflicts, or
/// one with as many fields.
struct Room {
    rows: usize,
    text: usize,
}

impl Default for Room {
    fn default() -> Self {
        Room {
            rows: MOST_ROWS,
            text: 2_000_000,
        }
    }
}

impl Room {
    fn is_used_up(&self) -> bool {
        self.rows == 0 || self.text == 0
    }

    /// The rows of both sides, as far as there is room for them.
    fn rows<'a>(
        &mut self,
        fields: &'a [FieldDiff],
        value: impl Fn(&'a FieldDiff, Side) -> Cow<'a, str>,
    ) -> [ConflictColumn; 2] {
        let mut columns = <[ConflictColumn; 2]>::default();
        for (place, field) in fields.iter().enumerate() {
            if self.is_used_up() {
                for column in &mut columns {
                    column.left_out = fields.len() - place;
                }
                break;
            }
            self.rows -= 1;
            let label = label_on_screen(&field.label);
            let notes = field.label == FieldName::Notes;
            for (column, side) in columns.iter_mut().zip([Side::Local, Side::Remote]) {
                let value = value(field, side);
                let row = ConflictRow {
                    label: label.clone(),
                    notes,
                    value: if notes {
                        paragraphs(&value)
                    } else {
                        line(&value)
                    },
                    differs: field.differs,
                };
                self.text = self.text.saturating_sub(row.label.len() + row.value.len());
                column.rows.push(row);
            }
        }
        columns
    }
}

/// What the rows of a field are called. The one name that comes from the file
/// is cut before it is put into its sentence.
fn label_on_screen(name: &FieldName) -> String {
    match name {
        FieldName::PluginDataOf(key) => FieldName::PluginDataOf(line(key)).shown(),
        _ => name.shown(),
    }
}

/// What one side of a conflict shows.
#[derive(Default)]
struct ConflictColumn {
    rows: Vec<ConflictRow>,
    /// How many fields there are besides that.
    left_out: usize,
}

/// One labelled row of a conflict column, already reduced to the string the
/// screen shows. Entry rows redact the password before it gets here.
struct ConflictRow {
    label: String,
    /// Written text, and not a value to compare letter by letter.
    notes: bool,
    value: String,
    differs: bool,
}

/// The value of a row that has nothing to redact.
fn plain_value(field: &FieldDiff, side: Side) -> Cow<'_, str> {
    Cow::Borrowed(match side {
        Side::Local => &field.local,
        Side::Remote => &field.remote,
    })
}

/// The database's own settings as two columns. There is at most one of these
/// per merge, so the element id below is a constant rather than an object id.
fn metadata_conflict_block(
    conflict: &MetadataConflict,
    pick: Side,
    room: &mut Room,
    words: &Words,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let columns = room.rows(&conflict.fields, plain_value);
    let title = words.settings.clone();
    titled_block(title, columns, ConflictKind::Metadata, "", pick, words, cx)
}

/// One group's two columns. Same shape as an entry conflict, minus the
/// password redaction it has no field for, plus the path, because two groups
/// can share a name and the user has to know which one they are deciding.
fn group_conflict_block(
    conflict: &GroupConflict,
    pick: Side,
    room: &mut Room,
    words: &Words,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let columns = room.rows(&conflict.fields, plain_value);
    let title = which_folder(conflict, words).into();
    titled_block(
        title,
        columns,
        ConflictKind::Group,
        &conflict.id,
        pick,
        words,
        cx,
    )
}

fn titled_block(
    title: SharedString,
    columns: [ConflictColumn; 2],
    kind: ConflictKind,
    id: &str,
    pick: Side,
    words: &Words,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(palette::text_muted())
                .child(title),
        )
        .child(two_columns(columns, [None; 2], kind, id, pick, words, cx))
        .into_any_element()
}

/// Which of the folders it is, however many have the same name.
fn which_folder(conflict: &GroupConflict, words: &Words) -> String {
    let folders = conflict.path.iter().chain([&conflict.name]);
    let steps = steps(folders.map(String::as_str));
    let steps: Vec<&str> = steps.iter().map(|step| &**step).collect();
    let place = match steps.is_empty() {
        true => top_level(),
        false => joined(&steps, " > "),
    };
    format!("{} · {place}", words.group)
}

fn conflict_block(
    conflict: &EntryConflict,
    pick: Side,
    room: &mut Room,
    words: &Words,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    // The value comes from the side being rendered, and the password is
    // redacted from that side's own view.
    let columns = room.rows(&conflict.fields, |field, side| {
        let view = match side {
            Side::Local => &conflict.local,
            Side::Remote => &conflict.remote,
        };
        conflict_field_value(view, field, side)
    });
    let modified = [conflict.local.modified, conflict.remote.modified];
    two_columns(
        columns,
        modified,
        ConflictKind::Entry,
        &conflict.id,
        pick,
        words,
        cx,
    )
}

fn two_columns(
    [local, remote]: [ConflictColumn; 2],
    [local_modified, remote_modified]: [Option<chrono::NaiveDateTime>; 2],
    kind: ConflictKind,
    id: &str,
    pick: Side,
    words: &Words,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    h_flex()
        .gap_3p5()
        .child(column(
            words,
            local,
            local_modified,
            pick == Side::Local,
            kind,
            id.to_string(),
            Side::Local,
            cx,
        ))
        .child(column(
            words,
            remote,
            remote_modified,
            pick == Side::Remote,
            kind,
            id.to_string(),
            Side::Remote,
            cx,
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn column(
    words: &Words,
    fields: ConflictColumn,
    modified: Option<chrono::NaiveDateTime>,
    selected: bool,
    kind: ConflictKind,
    entry_id: String,
    side: Side,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let header_bg = if selected {
        palette::blue_soft()
    } else {
        palette::sidebar()
    };
    let border = if selected {
        palette::blue()
    } else {
        palette::border()
    };
    // The light-mode value of `orange_soft`, inlined. In dark mode it stayed
    // near-white while the text on it is near-white too, which made the
    // differing fields, the entire point of this screen, unreadable.
    let highlight_bg = palette::orange_soft();
    let [ours, theirs] = &words.columns;
    let (title, device) = match side {
        Side::Local => ours,
        Side::Remote => theirs,
    };
    let below = words.below_the_title(device, modified);
    let entry_id_for_click = entry_id;

    let pick_chip = if selected {
        chip(words.keeping.clone(), ChipTone::Blue)
    } else {
        chip(words.keep_this.clone(), ChipTone::Gray)
    };

    // The element id must be unique per conflict and per kind, not just per
    // side: GPUI keys interactive state by id, and duplicated ids make the
    // first painted column swallow every later column's mouse-up.
    let mut col = v_flex()
        .flex_1()
        .id(SharedString::from(format!(
            "conflict-col-{}-{}-{}",
            match kind {
                ConflictKind::Entry => "entry",
                ConflictKind::Group => "group",
                ConflictKind::Metadata => "meta",
            },
            entry_id_for_click,
            side as u8
        )))
        .rounded(px(10.))
        .border_1()
        .border_color(border)
        .bg(palette::panel())
        .overflow_hidden()
        .child(
            h_flex()
                .gap_2p5()
                .items_center()
                .p_3()
                .border_b_1()
                .border_color(palette::border())
                .bg(header_bg)
                .child(
                    div()
                        .size(px(24.))
                        .rounded(px(5.))
                        .bg(if selected {
                            palette::blue()
                        } else {
                            palette::panel()
                        })
                        .border_1()
                        .border_color(if selected {
                            palette::blue()
                        } else {
                            palette::border()
                        })
                        .text_color(if selected {
                            palette::panel()
                        } else {
                            palette::text_muted()
                        })
                        .text_xs()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if selected { "✓" } else { words.mark }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(title.clone()),
                        )
                        .when(!below.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(palette::text_muted())
                                    .font_family("JetBrains Mono")
                                    .child(below),
                            )
                        }),
                )
                .child(pick_chip),
        );

    // Click anywhere on the header → make this the picked side. Wrapping
    // the whole column with on_click is also tempting, but field-row clicks
    // would then accidentally toggle the pick. Header-only is safer.
    col = col
        .hover(|s| s.border_color(palette::blue_border()))
        .pressable()
        .on_click(
            cx.listener(move |shell: &mut AppShell, _: &ClickEvent, _, cx| {
                shell.state().clone().update(cx, |state, cx| {
                    state.set_conflict_pick(kind, &entry_id_for_click, side, cx);
                });
            }),
        );

    let ConflictColumn { rows, left_out } = fields;
    let last = rows.len().saturating_sub(1);
    for (i, f) in rows.into_iter().enumerate() {
        let last = i == last;
        let value = f.value;
        let chip_el = if f.differs {
            Some(chip(words.differs.clone(), ChipTone::Orange))
        } else if !value.is_empty() {
            Some(chip(words.same.clone(), ChipTone::Gray))
        } else {
            None
        };
        col = col.child(
            v_flex()
                .gap_1()
                .p_3()
                .when(!last, |this| {
                    this.border_b_1().border_color(palette::border())
                })
                .when(f.differs, |this| this.bg(highlight_bg))
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(palette::text_faint())
                                .child(f.label.clone()),
                        )
                        .when_some(chip_el, |this, c| this.child(c)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette::text())
                        .font_family(if f.notes { "" } else { "JetBrains Mono" })
                        .child(value),
                ),
        );
    }

    if left_out > 0 {
        col = col.child(
            div()
                .p_3()
                .text_xs()
                .text_color(palette::text_faint())
                .child((words.fields_left_out)(left_out)),
        );
    }

    col.into_any_element()
}

/// `FieldDiff` is the protection-aware display source for every ordinary
/// field. Passwords keep an additional boundary check here so a future merge
/// refactor cannot pass their cleartext through to the GPUI element tree.
///
/// Building the password's text here rather than taking the row's own is what
/// makes that guard real, so this has to repeat the row's other rule too: two
/// secrets of one length redact to one string, and a screen that shows it
/// twice is asking the user to choose between two cells it never told apart.
fn conflict_field_value<'a>(view: &'a EntryView, field: &'a FieldDiff, side: Side) -> Cow<'a, str> {
    match &field.label {
        FieldName::Password if field.sides_read_alike => {
            Cow::Owned(side.told_apart(&redact_password(&view.password)))
        }
        FieldName::Password => Cow::Owned(redact_password(&view.password)),
        _ => match side {
            Side::Local => Cow::Borrowed(&field.local),
            Side::Remote => Cow::Borrowed(&field.remote),
        },
    }
}

fn redact_password(password: &str) -> String {
    if password.is_empty() {
        String::new()
    } else {
        hidden(password.chars().count())
    }
}

fn apply_button(words: &Words, cx: &mut Context<AppShell>) -> AnyElement {
    let about_the_file = words.about_the_file;
    div()
        .id("apply-resolution")
        .debug_selector(|| "apply-resolution".to_string())
        .h(px(30.))
        .px(px(14.))
        .rounded(px(6.))
        .bg(palette::blue())
        .border_1()
        .border_color(palette::blue_hover())
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette::panel())
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .child(
            gpui_component::Icon::from(gpui_component::IconName::Check)
                .with_size(gpui_component::Size::Size(px(13.)))
                .text_color(palette::panel()),
        )
        .child(words.apply.clone())
        .hover_press(palette::blue_hover())
        .on_click(
            cx.listener(move |shell: &mut AppShell, _: &ClickEvent, _window, cx| {
                shell.state().clone().update(cx, |state, cx| {
                    if about_the_file {
                        state.apply_file_conflict(cx);
                    } else {
                        state.apply_conflict_resolution(cx);
                    }
                });
            }),
        )
        .into_any_element()
}

fn bulk_button(
    id: &'static str,
    label: SharedString,
    side: Side,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .h(px(30.))
        .px(px(12.))
        .rounded(px(6.))
        .bg(palette::panel())
        .border_1()
        .border_color(palette::border_strong())
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette::text())
        .flex()
        .items_center()
        .justify_center()
        .child(label)
        .hover_press(palette::border())
        .on_click(
            cx.listener(move |shell: &mut AppShell, _: &ClickEvent, _window, cx| {
                shell.state().clone().update(cx, |state, cx| {
                    state.set_all_conflict_picks(side, cx);
                });
            }),
        )
        .into_any_element()
}

fn cancel_button(words: &Words, cx: &mut Context<AppShell>) -> AnyElement {
    let about_the_file = words.about_the_file;
    div()
        .id("conflict-cancel")
        .debug_selector(|| "conflict-cancel".to_string())
        .h(px(30.))
        .px(px(12.))
        .rounded(px(6.))
        .bg(palette::panel())
        .border_1()
        .border_color(palette::border_strong())
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette::text())
        .flex()
        .items_center()
        .justify_center()
        .child(words.cancel.clone())
        .hover_press(palette::border())
        .on_click(
            cx.listener(move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                shell.state().clone().update(cx, |state, cx| {
                    let _ = state.close_overlay(cx);
                });
                // The status bar goes on saying it, with a button that brings
                // the question back.
                if about_the_file {
                    return;
                }
                window.push_notification(
                    "Conflict left pending - click Sync now in Sync settings to retry.",
                    cx,
                );
            }),
        )
        .into_any_element()
}

/// Cheap clone of the conflict shape - separates the borrow lifetime from
/// the `Context<AppShell>` we hand to button listeners.
struct ConflictSnapshot {
    report: Arc<ConflictReport>,
    picks: Resolutions,
}

impl ConflictSnapshot {
    fn of(report: &Arc<ConflictReport>, picks: &Resolutions) -> Self {
        Self {
            report: Arc::clone(report),
            picks: picks.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ConflictSnapshot, EntryView, FieldDiff, FieldName, Room, Side, Words, conflict_field_value,
        plain_value, redact_password,
    };

    fn entry_view(password: &str) -> EntryView {
        EntryView {
            id: "entry-id".into(),
            title: "Example".into(),
            username: "alice".into(),
            password: zeroize::Zeroizing::new(password.to_string()),
            url: String::new(),
            notes: String::new(),
            modified: None,
            tags: Vec::new(),
            custom_data: Default::default(),
            custom_fields: Vec::new(),
            autotype: None,
            foreground_color: None,
            background_color: None,
            override_url: None,
        }
    }

    /// The times of a vault are in UTC, and a person reads them as those of
    /// this Mac. The head of a column says the same time as its rows.
    #[test]
    fn a_question_shows_the_time_here() {
        use chrono::TimeZone as _;
        let snapshot = ConflictSnapshot::of(&Default::default(), &Default::default());
        let here = chrono::Local
            .with_ymd_and_hms(2026, 12, 23, 18, 35, 0)
            .single()
            .expect("a time");
        let utc = here.naive_utc();
        let file = Words::of_a_file(&snapshot);
        assert_eq!(file.below_the_title("", Some(utc)), "2026-12-23 18:35");
        assert_eq!(file.below_the_title("", None), "");
        let sync = Words::of_a_sync(&snapshot);
        let shown = sync.below_the_title("Local · ", Some(utc));
        assert_eq!(shown, "Local · 2026-12-23 18:35");
        assert_eq!(sync.below_the_title("Local · ", None), "Local · -");
    }

    /// The outermost folder is the vault, and most programs give it no name.
    #[test]
    fn a_folder_is_shown_without_an_empty_step() {
        let words = Words::of_a_file(&ConflictSnapshot::of(
            &Default::default(),
            &Default::default(),
        ));
        for (path, name, shown) in [
            (vec![""], "Work", "Folder · Work"),
            (vec!["", "Work"], "Mail", "Folder · Work > Mail"),
            (vec!["Private"], "Work", "Folder · Private > Work"),
            (
                vec!["", ""],
                "Mail",
                "Folder · Folder without a name > Mail",
            ),
            (vec![], "", "Folder · Top level"),
        ] {
            let conflict = crate::keepass::merge::GroupConflict {
                id: String::new(),
                name: name.into(),
                path: path.into_iter().map(String::from).collect(),
                fields: Vec::new(),
            };
            assert_eq!(super::which_folder(&conflict, &words), shown);
        }
    }

    #[test]
    fn password_redaction_never_contains_cleartext() {
        let password = "correct horse battery staple";
        let rendered = redact_password(password);

        assert_eq!(rendered, "••• (28 characters)");
        assert!(!rendered.contains(password));
    }

    #[test]
    fn password_redaction_counts_characters_and_preserves_empty_state() {
        assert_eq!(redact_password("pässwörd"), "••• (8 characters)");
        assert_eq!(redact_password(""), "");
    }

    #[test]
    fn conflict_screen_ignores_cleartext_password_from_field_diff() {
        let view = entry_view("screen-secret");
        let unsafe_diff = FieldDiff {
            sides_read_alike: false,
            label: FieldName::Password,
            local: "must-not-render".into(),
            remote: "must-not-render".into(),
            differs: true,
        };

        let rendered = conflict_field_value(&view, &unsafe_diff, Side::Local);
        assert_eq!(rendered, "••• (13 characters)");
        assert!(!rendered.contains("screen-secret"));
        assert!(!rendered.contains("must-not-render"));
    }

    /// The screen lays out all conflicts at once, so what it shows of them has
    /// an end. The rows that are left out are counted.
    #[test]
    fn the_screen_shows_no_more_than_there_is_room_for() {
        let field = |label: FieldName, value: &str| FieldDiff {
            sides_read_alike: false,
            label,
            local: value.into(),
            remote: value.into(),
            differs: true,
        };
        let mut room = Room::default();
        let fields = vec![field(FieldName::Title, "Mail"); 3_000];
        let [local, remote] = room.rows(&fields, plain_value);
        assert_eq!((local.rows.len(), local.left_out), (3_000, 0));
        assert_eq!((remote.rows.len(), remote.left_out), (3_000, 0));
        let [local, remote] = room.rows(&fields, plain_value);
        assert_eq!((local.rows.len(), local.left_out), (2_000, 1_000));
        assert_eq!((remote.rows.len(), remote.left_out), (2_000, 1_000));
        assert!(room.is_used_up());

        let long = "a".repeat(1_000_000);
        let mut room = Room::default();
        let [local, _] = room.rows(
            &[field(FieldName::Url, &long), field(FieldName::Notes, &long)],
            plain_value,
        );
        assert!(local.rows[0].value.len() < 1_100);
        assert!((100_000..101_000).contains(&local.rows[1].value.len()));
        let [local, _] = room.rows(&vec![field(FieldName::Notes, &long); 100], plain_value);
        assert!(local.rows.len() < 10 && local.left_out > 90);
    }

    /// The name of plugin data comes from the file, and the screen is built
    /// anew with every frame.
    #[test]
    fn a_long_name_of_plugin_data_does_not_stop_the_window() {
        let field = FieldDiff {
            sides_read_alike: false,
            label: FieldName::PluginDataOf("key ".repeat(5_000_000)),
            local: "one".into(),
            remote: "two".into(),
            differs: true,
        };
        let start = std::time::Instant::now();
        for _ in 0..200 {
            let [local, remote] = Room::default().rows(std::slice::from_ref(&field), plain_value);
            assert!(local.rows[0].label.contains("key key"));
            assert!(local.rows[0].label.len() < 1_200);
            assert_eq!(local.rows[0].label, remote.rows[0].label);
        }
        let taken = start.elapsed();
        assert!(taken.as_millis() < 500, "{taken:?}");
    }

    /// Two secrets of one length redact to one string, and the screen builds
    /// the password cell itself rather than taking the row's, so the row's
    /// own disambiguation never reached it: both columns read `••• (8 characters)`
    /// while the user was being asked to choose between them.
    #[test]
    fn two_passwords_of_one_length_do_not_render_the_same_cell() {
        let mut local = entry_view("");
        local.password = "aaaaaaaa".to_string().into();
        let mut remote = entry_view("");
        remote.password = "bbbbbbbb".to_string().into();
        let field = FieldDiff {
            sides_read_alike: true,
            label: FieldName::Password,
            local: "••• (8 characters) · your version".into(),
            remote: "••• (8 characters) · the other version".into(),
            differs: true,
        };

        let here = conflict_field_value(&local, &field, Side::Local);
        let there = conflict_field_value(&remote, &field, Side::Remote);

        assert_ne!(here, there, "the screen has to tell the two sides apart");
        assert!(!here.contains("aaaaaaaa") && !there.contains("bbbbbbbb"));
    }

    #[test]
    fn protected_standard_fields_use_the_redacted_diff_value() {
        let mut view = entry_view("");
        view.title = "protected-title".into();
        let field = FieldDiff {
            sides_read_alike: false,
            label: FieldName::Title,
            local: "••• (15 characters)".into(),
            remote: "••• (12 characters)".into(),
            differs: true,
        };

        let local = conflict_field_value(&view, &field, Side::Local);
        let remote = conflict_field_value(&view, &field, Side::Remote);

        assert_eq!(local, "••• (15 characters)");
        assert_eq!(remote, "••• (12 characters)");
        assert!(!local.contains("protected-title"));
    }

    #[test]
    fn non_password_rows_preserve_each_side_and_empty_values() {
        let view = entry_view("");
        for (label, local, remote) in [
            (FieldName::Otp, "••• (32 characters)", ""),
            (FieldName::Tags, "work, admin", "work"),
            (
                FieldName::AdditionalFields,
                "API_KEY = ••• (12 characters)",
                "SAP_HOST = example.invalid",
            ),
        ] {
            let field = FieldDiff {
                sides_read_alike: false,
                label,
                local: local.into(),
                remote: remote.into(),
                differs: true,
            };

            assert_eq!(conflict_field_value(&view, &field, Side::Local), local);
            assert_eq!(conflict_field_value(&view, &field, Side::Remote), remote);
        }
    }
}
