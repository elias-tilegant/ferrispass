# P2.07 a: Parts of the new main window

The parts the new main window is put together from, each finished in every state and shown in the design gallery. The window itself still draws the old screen; nothing in the app uses these parts yet.

They live in `src/ui/ds/components/main_window/`. A part takes values, words and handlers. It knows no vault and no app state, opens nothing, copies nothing and keeps no time.

## The window

One sheet of paper lies on a colored ground. The sidebar stands on the ground; the list and the entry are the two tones of the sheet, without a line between them.

| Part | For | Not for |
|---|---|---|
| `WindowGround` | The whole window: ground, margin of 8, sheet with round corners in one or two tones | A popover or a dialog. It fills the window |
| `Sidebar` | The three zones, the foot with sync and lock, the tool that hides it | A list of entries |
| `PlaceZone` | Rows that belong together, with one stop for Tab. The middle one scrolls, brings the row the keys come to into view and keeps it clear of the fade | Rows on paper: its colors are made for the ground |
| `PlaceRow` | One place: a glyph or a vault mark, the name, and at the end a count, words or a sign. It folds, and takes what is dropped on it | An entry, for which there is `EntryRow` |
| `SyncLine` | How the sync stands, in the foot. Each state has a glyph of its own | A message about one entry, for which there is `Notice` |
| `VaultMark` | Which vault: a dot in the color of a team, a ring for one's own, a dashed ring for any other | A status. The colors mean a vault and nothing else |

GPUI clips to plain rectangles, so a row at the edge of the sheet would stick out at its round corners. The two tones are square, and the ground lies over them as a frame that is round inside. What is drawn on the sheet ends under the frame, and no part has to know a corner.

`sheet_radius` gives the radius of the sheet for the corner of a window: the two curves run in parallel, and the sheet keeps between 8 and 12.

## The list

| Part | For | Not for |
|---|---|---|
| `ListZone`, `SearchCapsule` | The title zone: search, the button for a new entry, and the thread at its lower edge | Another text field. The capsule means search |
| `WindowThread` | The time a copy has left, inset by 16. What has run out stays as a quiet line | The quick access panel, which has `CopyThread` |
| `ListHead` with a `Voice` | The name of the place with its count, and one line below it: what the marks mean, what is new, or that a copy counts down. With nothing to say, as with a single vault, the line is not there and the rows start higher | Two messages at once. There is one voice |
| `ListHead::kinds` | The kinds a search found, as words with counts. Without room for all of them the last ones give way to a verb that opens a pick; "All" and the chosen kind stay | A filter outside the search |
| `EntryList` | The rows. One stop for Tab, a fade while more follows, a group head that sticks | Places, which stand in a `PlaceZone` |
| `GroupHead` | The name of a group, 34 high, 28 over compact rows, and in a form that sticks | A heading for VoiceOver: it writes no node |
| `EntryRow` | One entry, 44 high or compact with 28. It says what the row shows, and in full where the row fades | A result in the quick access panel, which has `Row` |
| `EntryTile` | The square of an entry, in the row and large in the title. A website icon takes its place when it has the pixels for it, and else stands on it in its own size | An icon next to words, for which there is a glyph |
| `FadingName` | A name that may be too long. Its last 24 points fade and a tooltip has all of it | A host or a number: both of their ends say something, so they lose their middle |

`list_width` says how wide the list is in a window.

## The entry

Everything stands on one axis: labels end on its left, values start on its right.

| Part | For | Not for |
|---|---|---|
| `EntryColumn` | The verbs of the entry on top and the column below, which scrolls and fades while more follows | The list. Its rows have no axis |
| `EntryTitle` | Tile, title, what it is with the folder it is in, who can see it. A title of more than 24 characters is smaller and takes up to two lines. An entry whose kind is not certain has no word for it | The title while it is edited, for which there is `EditTitle` |
| `Notice` | One sentence about the entry with one verb | The result of a press, which belongs under the button |
| `FirstStep` | What has to happen before the main action, with the entry that does it | Advice. Without the step the action fails |
| `MainAction` with a `StateLine` | The one thing the entry is for, a second way to do it, and what became of it or what is missing | A second main action. It is the one copper surface of the window |
| `FieldLine` | One value to copy: plain text, an identifier, a secret or a code. A text or an identifier that is cut has a tooltip with all of it, a secret never | A value nobody copies, for which there is `Facts` |
| `SystemLine` | The systems of a landscape by role, up to three beside each other, more in a second row. A role without an entry says so | Folders or tags |
| `Facts` | Short values to read, one line each. The last row of an entry is one too | Secrets |
| `NoteText` | Notes under a label, or the text of a secure note without one | One short value, for which there is `Facts` |
| `EntryTop` | The head from the title to the main action with the room between its parts | Anything that scrolls into a second screen: it is what shows first |

`EntryShape::for_width` turns the width of the entry into the step it is on, and the parts read their measures off it. None of them looks at a width itself.

| Entry up to, at text size 13 | What it gives up |
|---|---|
| 600 | In a copied line the dots give way to the words |
| 550 | The first step has no copy button |
| 520 | Smaller labels, gaps, title and tile, the second action below the first, short words |
| 340 | The label stands above its value |

Larger text needs more room, so the steps count in points of the text.

## The editor

The same axis. The edge of a field is 10 further out than its text, so a value does not move when the entry is edited.

| Part | For | Not for |
|---|---|---|
| `EditBar` | How much is not saved, Cancel and Save, and in the same place the question on leaving. The short words stand wherever the long ones have no room. In the stacked entry the count is left out, the question gets a line under its answers | A dialog. Nothing covers the window |
| `EditTitle` | Tile, title and up to two picks | A third pick, which gets an `EditLine` |
| `EditLine` | A label with one field, or a few short ones beside each other. A changed value has a heavier label, also the second or third of a line | Two long fields: each needs its line |
| `EditField` | Typing: one line, several lines, or a frame around an input of the caller's | The secret itself: it comes in a `SecretInput`, which wipes its text, through `EditField::framing` |
| `HiddenField` | A secret nobody has started to change | A secret that shows or is typed, for which there is `EditField::framing` |
| `SelectField` | A value to pick. It opens nothing itself | Free text |
| `EditNote` | A wrong value, whom a change reaches, whether the entry is complete | A failure to save, for which there is `Notice` |
| `SaveButton` | Saving. Calm while something is wrong, and then it leads there | Any other button |

## Controls

`Tool` is a glyph that does something, `QuietVerb` words that do. Both are made for the three surfaces of this window (`Underlay`) and for its narrow entry, where a verb has short words. Elsewhere the design system has `IconButton` and `Button`.

`LiveLine` is a view around one part that counts down. It draws that part again once a second, or ten times a second for the ring of a code, and stops when the time is up. The thread has its clock already, `CopyClock`. GPUI also draws the views a changed one stands in. So the window has to put sidebar, list and entry into views of their own and cache them while no assistive technology runs. Then a second that passes in the entry draws the entry, and neither the sidebar nor the list. The entry cannot be cached in smaller pieces: a cached view needs a size that is known before its contents are. A cached view is silent for VoiceOver.

## Secrets

- A hidden secret is not handed to a part at all. It shows as twelve dots, whatever its length, and VoiceOver reads "Password, hidden".
- `FieldLine::revealed` takes the secret as a `Zeroizing<String>`. What GPUI keeps of a text it drew is not wiped, as in `SecretField`.
- A shown secret goes into the accessibility tree only with `FieldLine::assistive`, and there as a value, never as part of a name.
- A one-time code never reaches a part. The line shows how long it holds.
- A shown secret has no tooltip, however long it is. It wraps instead.
- `FieldLine` has no `Debug`.

## Focus and VoiceOver

Rows, the search and the values of an entry have their ring inside the edge, because there is no room outside. Everything else has it outside, with a gap of 1. On the ground the ring is `ground.focus`, since copper reaches only 2.7:1 there.

Every node goes through `spoken` in `nodes.rs`, which does nothing in the app and keeps a copy in a test. So a test can read what a whole part says. A scan fails when a role does not go through it.

Tiles, vault marks, group heads of the list, dots and the thread write no node.

What happens without a key press is read out by itself, once:

| What | How | Part |
|---|---|---|
| Something was copied, and when it is cleared | Politely | `FieldLine::copied`, `Voice::Copied` |
| It was cleared | Politely | `FieldLine::cleared` |
| What became of the first step or the main action | Politely | `FirstStep::said`, `StateLine::told` |
| What is new in the list | Politely | `Voice::News` |
| Saved, or how much a search found | Politely, when the window says so | `Announcement` |
| The question on leaving, and the one before a production system | At once | `EditBar::asks`, `StateLine::asks` |
| A wrong value | At once | `EditNote::wrong` |
| A failed save | At once | `Notice` in the tone `Danger` |
| A sync that needs somebody | At once, when the window says so | `Announcement::at_once` |

`announced` in `nodes.rs` makes such a line. It is a text with a value and a live node, not a node with the role status or alert. AccessKit reads out the value of a live node on a Mac and nothing else, and makes a group of either role. The text must not count down, or VoiceOver would read each second: the parts take the sentence apart from the words with the seconds on the screen, and it says "cleared in 10 seconds" for as long as the copy runs.

A notice of another tone, the count in the editor and what is still missing are read in their place and not by themselves. They stand there from the start, and somebody would hear them with every entry they open.

## Tokens

New in `design/tokens.json`: `ground.*`, `bg.entry`, `bg.entry.hover`, `entry.line`, `ground.mark.edge`, `ground.selected.focus`, `clipboard.thread.rest`, the sizes `height.list.head` (58), `height.tile.lg` (60) and `radius.tile.lg` (14), and the text styles `identifier`, `monogram.lg` and `monogram.md`. `width.sidebar` is 224.

The vault colors changed in light, so that one value reaches 3:1 on paper and on the ground: teal, plum, moss and slate. With increased contrast they keep the darker values made for paper, and on the ground each dot gets a ring in `ground.text`.

Under the pointer a sidebar row is a little lighter, and there the vault colors reach 2.6:1 in light. The name beside the dot carries the meaning.

A second color world changes the `ground.*` values and nothing else.

## The gallery

"Main window parts" has every part in every state, at full width, narrow and stacked. The other pages are the window put together from them:

| Page | Vault |
|---|---|
| Main window, 1180 by 760 and 900 by 600 | A consultant's with an SAP system open |
| Main window, many folders | The same with 14 folders, so that the sidebar scrolls |
| Main window, a private vault | A private person's: mail, films, books, a bank, the Wi-Fi and a note, with the folders "Family" and "Finances" |
| Main window, no folders | The same without a folder and without a sync. The entry that is open says nothing about its kind, because it is not certain |
| Main window, the editor | The consultant's entry while it is edited, with the keyboard in the password |

Names, hosts and icons are made up. The lock button is the chest, `Chest`, whose lid shuts under the pointer; a locked vault has the shut one at its end.

## Tests

| Rule | Test |
|---|---|
| The steps of the entry and the width of the list, at every border | `each_step_begins_at_its_border`, `the_list_has_its_width_at_every_border`, `the_steps_count_in_points_of_the_text` |
| Nothing sticks out at the corners, and the frame takes no click | `the_ground_frames_the_corners_over_everything_else`, `the_frame_takes_no_click` |
| A hidden secret gives no length | `a_hidden_secret_says_no_length`, `the_fields_say_what_they_are` |
| Only a text or an identifier that is cut has a tooltip, a secret and a code never | `only_a_value_everybody_may_see_has_a_tooltip`, `only_what_is_cut_has_a_tooltip` |
| A secret is in the tree only while it shows to assistive technology | `the_tree_gets_a_secret_only_while_it_shows_to_assistive_technology` |
| A line that is not for a secret keeps none | `another_line_keeps_no_secret` |
| A line cannot be printed | `a_line_cannot_be_printed` |
| What each part says | `the_sidebar_reads_as_places`, `a_row_says_everything_in_one_name`, `the_head_says_title_notice_and_step`, `the_line_reads_as_a_list`, `the_bar_counts_and_asks` and others beside the parts |
| What is read out by itself, how soon, and without the seconds | `a_copy_is_read_out_once_and_politely`, `a_copy_in_the_head_is_read_out_once`, `a_step_that_was_done_is_read_out`, `the_line_under_the_button_is_read_out_when_it_comes_up`, `the_bar_counts_and_asks`, `an_announcement_is_only_heard` |
| A decoration has no node | `a_tile_says_nothing`, `a_mark_says_nothing`, `a_name_writes_no_node`, `the_head_says_its_name_and_what_is_new` |
| Every node can be read by a test | `every_node_of_the_parts_can_be_heard_by_a_test` |
| Every control of a window is reached with Tab and shows one ring | `every_control_of_a_composed_window_shows_its_ring` |
| One copper surface in a window | `a_composed_window_has_one_copper_surface` |
| Nothing is drawn while nothing changes | `a_composed_window_rests` |
| A countdown draws its line, and neither the sidebar nor the list | `a_countdown_draws_only_its_own_line`, `a_countdown_leaves_the_sidebar_and_the_list_alone` |
| The row the keys come to is in view and clear of the fade | `the_row_the_keys_come_to_is_in_view` |
| An entry fades at its lower edge without a handle of the caller's | `a_column_fades_without_a_handle_of_the_callers` |
| Words give way before they are cut | `the_count_is_never_cut`, `the_question_shows_at_every_width`, `many_kinds_stay_inside_the_head`, `no_line_starts_with_the_dot` |
| A website icon is never drawn larger than it is | `a_website_icon_fills_its_tile_or_stands_on_it` |
| The samples of a private person say nothing about work | `a_private_vault_says_nothing_about_work` |
| A copy moves nothing | `a_copy_does_not_move_the_lines`, `the_state_line_moves_nothing` |

Each of these was made to fail once by taking its rule out:

| Taken out | Fails |
|---|---|
| `assistive` as a condition for the value in the tree | `the_tree_gets_a_secret_only_while_it_shows_to_assistive_technology` |
| A shown secret kept out of the name | `the_tree_gets_a_secret_only_while_it_shows_to_assistive_technology` |
| "hidden" in the name of a hidden secret | `a_hidden_secret_says_no_length` |
| Only a secret line takes a secret | `another_line_keeps_no_secret` |
| No tooltip for a shown secret | `only_a_value_everybody_may_see_has_a_tooltip`, `a_line_cannot_be_printed` |
| No `Debug` for a line | `a_line_cannot_be_printed` |

## Limits

- The vault keeps a website icon with at most 64 pixels to a side. That fills the tile of a row, but not the large tile on a Retina display, which has 120. There the icon stands in the middle of the tile with round corners of its own. No icon is drawn larger than it is, as `SECURITY.md` says. With 128 pixels in the vault the large tile would be filled without a change here.
- GPUI breaks a line of text by the widths of single letters, so now and then one word earlier than a browser. The Kit's input for several lines keeps room for the caret at the right edge and breaks earlier still.
- The rows of the list are plain children. A list that draws only the rows it shows is up to the window; `EntryList::more` and `EntryList::sticky` are there for it.
