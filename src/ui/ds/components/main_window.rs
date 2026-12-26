//! The parts of the main window: everything it is put together from that no
//! other component is.
//!
//! The window is one sheet of paper on a colored ground. [`WindowGround`]
//! draws the ground and the two tones of the sheet, [`Sidebar`] stands on the
//! ground, [`ListZone`], [`ListHead`] and [`EntryRow`] on the first tone, and
//! [`EntryColumn`] with everything about one entry on the second. How wide
//! the list is and what an entry gives up as it gets narrower are functions
//! in `measure.rs`; the parts of an entry take the [`EntryShape`] that comes
//! out of them. [`Slip`] is a second piece of paper under the sheet, for what
//! came by itself.
//!
//! The parts take values, words and handlers. They know no vault, open
//! nothing, copy nothing and keep no time. What a part shows is up to its
//! caller. A secret is handed to a part only while it shows, in a string that
//! is wiped once the part is drawn. What GPUI keeps of a text it drew is not,
//! as in `SecretField`. `docs/redesign/p2-07a-window-parts.md` says what each
//! part is for.

mod answers;
mod asked;
pub(super) mod axis;
mod blank;
mod carried;
pub(super) mod control;
mod drop_list;
mod edit_bar;
mod edit_head;
mod edit_kinds;
mod edit_password;
mod edit_picks;
mod edit_place;
mod edit_rule;
mod edit_words;
mod editor;
mod entry_head;
mod entry_list;
mod entry_row;
mod facts;
mod field_line;
mod fold;
mod held;
mod in_view;
mod label;
mod list_foot;
mod list_head;
mod live;
pub(super) mod main_action;
pub(super) mod mark;
mod measure;
pub(super) mod name;
pub(super) mod nodes;
pub(super) mod prose;
mod sheet;
mod sidebar;
mod slip;
mod system_line;
mod tile;
mod version_rows;

// What the parts of the settings window share with these.
#[cfg(test)]
pub(crate) use nodes::heard;
pub(crate) use prose::prose;
pub(super) use {
    control::{Press, inside_ring, keep_press, outside_ring, ring_instead_of_edge},
    drop_list::{DropList, DropRow, Hands, Sign, Speaks, Typed, cover},
    editor::width_of,
    name::{tip, wrapped},
    nodes::{announced, spoken},
};

pub use answers::{Answer, Answers};
pub use asked::{Doubt, EitherWay, FieldName, WhyAsked};
pub use axis::EntryColumn;
pub use blank::{AxisLine, BlankTitle, Shelf, Welcome};
pub use carried::{Carried, CarriedCard};
pub use control::{QuietVerb, Tool, Underlay, VerbSize, VerbTone};
pub use drop_list::HangRoom;
pub use edit_bar::{EditBar, SaveButton};
pub use edit_head::{EditSays, EditTitle, SaysRoom};
pub use edit_kinds::{KindChoice, KindPick, KindWords, KindsOpen};
pub use edit_password::{OtherVersion, PasswordField};
pub use edit_picks::Picks;
pub use edit_place::{PlaceChoice, PlaceList, PlacePick, PlaceWord};
pub use edit_rule::{RuleKind, RuleList, RulePick};
pub use edit_words::AddLine;
pub use editor::{EditField, EditLine, EditNote, EditPart, HiddenField, RemovedField, SelectField};
pub use entry_head::{EntryTitle, EntryTop, FirstStep, Notice, NoticeTone};
pub use entry_list::EntryList;
pub use entry_row::{ENTRY_ROW, ENTRY_ROW_GAP, EntryRow, RowName, RowWord};
pub use facts::{Fact, Facts, NoteText};
pub use field_line::{FieldLine, differ_at};
pub use fold::{FOLD, GONE, GONE_ROWS, fold, fold_above, gone_above, more_below};
pub use held::{Edge, HeldBlock, MoreBelow};
pub use in_view::{DRAWN_WHOLE, brought_into_view, rows_to_draw};
pub use list_foot::ListFoot;
pub use list_head::{
    GROUP_HEAD, GROUP_HEAD_STICKS, GroupHead, KindWord, ListHead, ListZone, SearchCapsule, Voice,
    VoiceLine, WindowThread,
};
pub use live::LiveLine;
pub use main_action::{MainAction, StateLine};
pub use mark::VaultMark;
pub use measure::{
    EntryShape, EntryStep, LIST_MAX, LIST_MIN, entry_width, list_width, sidebar_width,
};
pub use name::{FadingName, in_a_sentence};
pub use nodes::Announcement;
pub use sheet::{GROUND_MARGIN, WindowGround, sheet_radius};
pub use sidebar::{
    HintLine, Measured, PlaceRow, PlaceZone, Sidebar, SyncLine, SyncState, ZoneHead, moved,
    neighbors, places_to_draw,
};
pub use slip::{LiesOn, Slip};
pub use system_line::{SystemLine, SystemRole, SystemStop};
pub use tile::{EntryTile, TileLetter};
pub use version_rows::{NowRow, VersionRow, VersionRows};
