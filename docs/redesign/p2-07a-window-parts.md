# P2.07 a: Parts of the new main window

The parts the new main window is put together from, each finished in every state and shown in the design gallery. The window itself still draws the old screen; nothing in the app uses these parts yet.

They live in `src/ui/ds/components/main_window/`. A part takes values, words and handlers. It knows no vault and no app state, opens nothing, copies nothing and keeps no time.

## The window

One sheet of paper lies on a colored ground. The sidebar stands on the ground; the list and the entry are the two tones of the sheet, without a line between them.

| Part | For | Not for |
|---|---|---|
| `WindowGround` | The whole window: ground, margin of 8, sheet with round corners in one or two tones | A popover or a dialog. It fills the window |
| `Sidebar` | The three zones, the foot with sync, settings and lock, the tool that hides it | A list of entries |
| `PlaceZone` | Rows that belong together, with one stop for Tab. The middle one scrolls, brings the row the keys come to into view and keeps it clear of the fade. `brings` does the same once for a row that was marked anew | Rows on paper: its colors are made for the ground |
| `PlaceRow` | One place: a glyph or a vault mark, the name, and at the end a count, words or a sign. Of words with a number, such as "10 notices", the number stands alone before the name is cut. It folds, and takes what is dropped on it. `current` is the place the list shows, `has_match` the one the selected match of a search is in | An entry, for which there is `EntryRow` |
| `SyncLine` | How the sync stands, in the foot. Each state has a glyph of its own | A message about one entry, for which there is `Notice` |
| `Slip` | Something that came by itself and that somebody has to know, on a slip of paper under the sheet or at the foot of the lock screen. It stays until it is closed. One lies there at a time | The answer to something somebody has just done. That stands where it was done |
| `VaultMark` | Which vault: a dot in the color of a team, a ring for one's own, two linked rings for one that others get to as well, a dashed ring for any other | A status. The colors mean a vault and nothing else |

GPUI clips to plain rectangles, so a row at the edge of the sheet would stick out at its round corners. The two tones are square, and the ground lies over them as a frame that is round inside. What is drawn on the sheet ends under the frame, and no part has to know a corner.

A folder stands 16 further in than the one it is in, down to the fourth level; deeper ones stand in one place. The sidebar gets no wider with a large text, so there the steps get smaller and the name keeps 40 pixels.

`sheet_radius` gives the radius of the sheet for the corner of a window: the two curves run in parallel, and the sheet keeps between 8 and 12.

## The list

| Part | For | Not for |
|---|---|---|
| `ListZone`, `SearchCapsule` | The title zone: search, the button for a new entry, and the thread at its lower edge | Another text field. The capsule means search |
| `WindowThread` | The time a copy has left, inset by 16. What has run out stays as a quiet line | The quick access panel, which has `CopyThread` |
| `ListHead` with a `Voice` | The name of the place with its count, and one line below it: what the marks mean, what is new, or that a copy counts down. With nothing to say, as with a single vault, the line is not there and the rows start higher | Two messages at once. There is one voice |
| `ListHead::kinds` | The kinds a search found, as words with counts. Without room for all of them the last ones give way to a verb that opens a pick; "All" and the chosen kind stay | A filter outside the search |
| `EntryList` | The rows. One stop for Tab, a fade while more follows, a group head that sticks. The window says when it is `empty`, and then Tab passes it by, or `unselected`, and then the list has the ring that otherwise its selected row has | Places, which stand in a `PlaceZone` |
| `GroupHead` | The name of a group, 34 high, 28 over compact rows, and in a form that sticks | A heading for VoiceOver: it writes no node. In the form that sticks it takes the clicks on the rows it hides |
| `EntryRow` | One entry, 44 high or compact with 28. It says what the row shows, and in full where the row fades | A result in the quick access panel, which has `Row` |
| `EntryTile` | The square of an entry, in the row and large in the title. A website icon takes its place when it has the pixels for it, and else stands on it in its own size. A website without an icon has the first letter of its name there, `TileLetter`, so that a list of websites is no column of the same globe. The globe is left for a name without a letter and for compact rows | An icon next to words, for which there is a glyph |
| `FadingName` | A name that may be too long. Its last 24 points fade and a tooltip has all of it | A host or a number: both of their ends say something, so they lose their middle |

`list_width` says how wide the list is in a window, and `sidebar_width` the same for the sidebar. That one has 224 points and grows with the text, up to 300, but only into room the entry does not need: at 900 wide it stays at 224.

In a row the name keeps most of the room: the role before it and the word after it take at most half between them and then fade, with a tooltip. A legend that has no room for every vault leaves out the last ones and says how many; the tooltip has all of them.

## The entry

Everything stands on one axis: labels end on its left, values start on its right.

| Part | For | Not for |
|---|---|---|
| `EntryColumn` | The verbs of the entry on top and the column below, which scrolls and fades while more follows | The list. Its rows have no axis |
| `EntryTitle` | Tile, title, what it is with the folder it is in, who can see it. A title of more than 24 characters is smaller and takes up to two lines. An entry whose kind is not certain has no word for it | The title while it is edited, for which there is `EditTitle` |
| `Notice` | One sentence about the entry with one verb | The result of a press, which belongs under the button |
| `FirstStep` | What has to happen before the main action, with the entry that does it | Advice. Without the step the action fails |
| `MainAction` with a `StateLine` | The one thing the entry is for, a second way to do it, and what became of it or what is missing. The room for the line is always there, one line in a wide entry and two in a narrow one, so a question moves nothing. Only in the stacked entry can the sentence of a question be longer than its line; it is never cut and takes a second one, and what is below moves down. `StateLine::confirms` is the question before a production system: its first word stands where labels do, and the system with the user stands behind it. `MainAction::asks_first` is the question before something is gone for good: it stands where the buttons were, the button below it is the way out, and the answer is a word in red beside that. What is below moves down for it | A second main action. It is the one copper surface of the window |
| `FieldLine` | One value to copy: plain text, an identifier, a secret or a code. A text or an identifier that is cut has a tooltip with all of it, a secret never. A website and a user name are texts; an identifier, in the monospaced font, is the host of a server, an id or a code | A value nobody copies, for which there is `Facts` |
| `SystemLine` | The systems of a landscape by role, up to three beside each other, more in a second row. A role without an entry says so. A system that opens something is a button in the primary color, with a line under it while the pointer is on it, any other only an item of the list | Folders or tags |
| `Facts` | Short values to read, one line each. The last row of an entry is one too | Secrets |
| `NoteText` | Notes under a label, or the text of a secure note without one | One short value, for which there is `Facts` |
| `EntryTop` | The head from the title to the main action with the room between its parts | Anything that scrolls into a second screen: it is what shows first |

`EntryShape::for_width` turns the width of the entry into the step it is on, and the parts read their measures off it. None of them looks at a width itself.

| Entry up to, at text size 13 | What it gives up |
|---|---|
| 600 | In a copied line the dots give way to the words |
| 520 | Smaller labels, gaps, title and tile, the second action below the first, short words |
| 340 | The label stands above its value |

Larger text needs more room, so the steps count in points of the text.

There is a step in the other direction for the pages without an entry. From a window of 1440 on (`EntryShape::roomy`) the figure is 120 wide and the title larger, so that the free room looks intended.

## Words without room

Names come from people and labels in several languages, so any of them can be too long for its place. Each kind of text has one rule, in one place:

| Text | Without room | Rule in |
|---|---|---|
| A label of the axis | Takes up to three lines in its column, then an ellipsis with a tooltip. The row says the whole | `axis::label` |
| A sentence, notes, who can see an entry | Takes more lines | `name::wrapped` |
| A name in a row | Fades at its end, with a tooltip | `FadingName` |
| The title | Two lines, then it is cut, with a tooltip | `CutValue::in_lines` |
| The label of a button, a short value to read | Is cut at its end, with a tooltip | `CutValue::at_end` |
| A host, an id | Is cut in its middle, with a tooltip. No dot, dash or space is left beside the ellipsis | `CutValue::new` |
| A verb | Its short words, then no words but its glyph, then cut; with a tooltip each time | `QuietVerb` |
| What a copy says beside its value | The short sentence, then none. VoiceOver reads the long one | `Fitting` |
| The dots of a secret | Get fewer, before a word or a verb beside them is cut. They say no length | `FieldLine`, `HiddenField`, `PasswordField` |
| Typed text in a field | Fades at its end until somebody is in the field. A hidden secret does not | `EditField` |
| The kinds of a new entry | Stand closer, then one word opens a list of them | `KindWords` |
| The ring of a code | Is left out whole, before anything beside it is cut | `Yielding` |
| The verb that clears a copy | Is cut at its end, with a tooltip. Beside a shown secret it is left out whole, so that the secret does not move | `FieldLine` |

A part never lies on another, and nothing reaches out of its line. Where a line has room for some of its parts, the rest goes on below: the fields of an `EditLine`, each with its label, the buttons of an `AddLine`, and the question of an `EditBar` under its answers. In a narrow entry the verbs of that bar lose their keys, the count its long words.

A name written from right to left starts at the right and fades at the left.

A control without a handler is no stop for Tab and has no hand for a pointer.

`EntryColumn` goes where the keyboard goes, on the page of an entry, of an earlier version and of a question. The line that Tab or an arrow key leads to shows whole, clear of the fade at the top and of the fade or the held answers at the bottom. Of a line that is higher than the page it is the part with the keyboard. The ring says where that is, so a part of the page has to do nothing for it; one that is not drawn with `line` says `whole_line`. A click never scrolls the page, and neither does a second key on the same button. The form of an entry scrolls by itself and does the same for its fields.

## The editor

The same axis. A field starts 11 before the axis, so a value does not move sideways when somebody starts to edit. Tile and name keep their height. The fields come up into the room of the main action, all by the same amount; `only_the_fields_come_up_when_somebody_starts_to_edit` measures it.

| Part | For | Not for |
|---|---|---|
| `EditBar` | How much is not saved, Cancel and Save. In the same place the question on leaving, `EditBar::asks`, and the three ways on after a save that failed, `EditBar::failed` | A dialog. Nothing covers the window |
| `SaveButton` | Saving. Calm while something is wrong, and then it leads there | Any other button |
| `EditTitle` | Tile and name, and under it a word for the kind and one for the place | A third word, which gets an `EditLine` |
| `KindWords` | What the entry is. A new one has the kinds as words while they fit beside the axis, otherwise one word opens a list of them | Deciding which kinds there are: it shows what it is given |
| `PlaceWord` with a `PlaceList` | The vault and the folder in one word, with a plain list, or with a tree and a line to search in | Moving the entry: the caller does that when it saves |
| `EditSays` | One sentence about the whole entry between its head and its fields: what is missing, that it changed elsewhere, that saving failed. Without one the fields begin right under the head. An SAP system keeps the line, because there it comes and goes while somebody types. The names in it lead to their fields | A wrong value, which says so under its field |
| `EditLine` | A label with one field, or a few short ones beside each other, which close up first and then go on in a second line | Two long fields: each needs its line |
| `EditField` | Typing: one line, several lines, or a frame around an input of the caller's. A press anywhere in the frame is one in the field | A password, for which there is `PasswordField` |
| `HiddenField` | A hidden secret with tools of the caller's, such as the key of a one-time code. Typing or pasting replaces all of it | A password or a number, for which there is `PasswordField` |
| `PasswordField` | The password: hidden, shown, typed or empty, with the eye and the die. Without the die it is the field for the number, the PIN and the security code of a card | Making passwords: it says that the die was pressed |
| `RuleList` | What the die rolls: the kind with an example, the length, symbols, no look-alikes, and how strong the last one is | A page of settings |
| `OtherVersion` | The value from elsewhere under the field, with the verb that takes it | A choice between two entries |
| `SelectField` | A value to pick. It opens nothing itself | Free text |
| `EditNote` | A line under a field: a hint, what was rolled, or what is wrong with the value | A failure to save, for which there is `EditSays::failed` |
| `RemovedField` | What becomes of a value somebody removed, where its field was, with the arrow that brings it back. Is another field with the same label left, an `EditNote` under that one says it | A question whether to remove it |
| `AddLine` | What the entry can have besides, a small button each | What it has already |

A changed value has a dark, heavier label and an arrow in its field that takes this one change back: `changed` and `on_undo` of every field, and of the words under the name. Color is not needed to see it.

The notice after a new password was saved is a `Notice` of the reading view. With two verbs they stand below its sentence.

### The die

After a roll the die in the password field shows another side, never the same twice in a row. After a click it hops and turns once. After a key, while VoiceOver runs, with Reduce Motion, and near a production sign-in with `PasswordField::still`, only the side changes. The new password is there at once and nothing waits for the die.

### Lists

A list hangs under the word or field that opened it, over everything beside it. The keyboard is on the list, which marks one row; the arrow keys and the pointer move the same mark. Return takes the row, Escape and a press outside close the list. A letter goes to the next row that starts with it, a digit takes the row that shows it.

An entry cuts off what hangs out of it, so a list near its lower edge needs room. `HangRoom` gives it: the caller hands the same one to `EntryColumn::lists` and to the parts that have lists, and the entry scrolls as far as the list needs.

## Two sides that differ

For a page that asks which of two states stays. Both sides stand below each other on the axis, so that a value is compared line by line.

| Part | For | Not for |
|---|---|---|
| `WhyAsked` | What differs, as a heading with a sign in the column of the labels, and in one or two sentences why somebody is asked | A message about one entry, for which there is `Notice` |
| `FieldName` | The name of a field over its two sides, where more than one field differs | A page about one field: its heading says what it is |
| `FieldLine::side`, `FieldLine::close` | One side: higher and with a larger value where a single field differs, lower and without a hairline where several do. `differs_from` draws a line under a secret from the first character that differs, and `description` says the same to VoiceOver | A value that is only read, for which there is `Facts` |
| `Answers` with two `Answer`s | The question and its two answers, as large as each other to the pixel, with what becomes of the side nobody takes. None is chosen for somebody and none is copper. A chosen one has a strong edge and no check mark, since nothing is saved yet. Below each other where a label has no room | A question with a safe answer, such as the one before a production system |
| `HeldBlock` with an `Edge` | The answers at the lower edge while the page is longer than the window. Scrolled to its end, the block is in its place, and nothing moves | A bar that is always there, for which there is `EditBar` |
| `MoreBelow` | How much of what has to be read is hidden behind the block. A press leads there | The fade, which only says that something follows |
| `Doubt` | What helps where somebody is not sure, with one verb | An answer |
| `EitherWay` | The name of what holds whichever side is taken | A field that differs |
| `ListFoot` | One sentence under the list about all that stands in it. It does not scroll | News, for which there is `ListHead` |

`EntryShape::in_height` takes the height of the window as well. In one less than 640 high a page that asks has its small form, `EntryShape::brief`, as in a narrow entry: the answers have to show together with what they are about.

## Controls

`Tool` is a glyph that does something, `QuietVerb` words that do. Both are made for the three surfaces of this window (`Underlay`) and for its narrow entry, where a verb has short words. Elsewhere the design system has `IconButton` and `Button`.

`LiveLine` is a view around one part that counts down. It draws that part again once a second, or ten times a second for the ring of a code, and stops when the time is up. The thread has its clock already, `CopyClock`. GPUI also draws the views a changed one stands in. So the window has to put sidebar, list and entry into views of their own and cache them while no assistive technology runs. Then a second that passes in the entry draws the entry, and neither the sidebar nor the list. The entry cannot be cached in smaller pieces: a cached view needs a size that is known before its contents are. A cached view is silent for VoiceOver.

## Secrets

- A hidden secret is not handed to a part at all. It shows as twelve dots, whatever its length, and VoiceOver reads "Password, hidden".
- `FieldLine::revealed` takes the secret as a `Zeroizing<String>`. What GPUI keeps of a text it drew is not wiped, as in `SecretField`.
- A shown secret goes into the accessibility tree only with `FieldLine::assistive`, and there as a value, never as part of a name. It is a text of its own after the line, because VoiceOver does not read the value of a button.
- The text of a secure note goes into the tree only with `NoteText::assistive`. Other notes are no secret and are always in it.
- A one-time code never reaches a part. The line shows how long it holds.
- A shown secret has no tooltip, however long it is. It wraps instead.
- `FieldLine` has no `Debug`.
- `PasswordField::revealed` and `OtherVersion::revealed` take a secret in the same way, and `assistive` holds for them too. While somebody types, the password is in the caller's `SecretInput`, which wipes itself; `SecretInput::in_password_field` takes its frame and its own eye away.
- The number of a card, its PIN and its security code are secrets like a password: `FieldLine::number` and `PasswordField::number`. The number shows in groups of four if it has 13 to 19 digits, and as it was typed otherwise: a library card is a card too. A copy has no groups, so the caller copies the value and not what shows.
- `HiddenField` and `PasswordField` say that somebody typed or pasted over a hidden secret, `Replaced`. Nothing of the old one is left then.

## Focus and VoiceOver

Rows, the search and the values of an entry have their ring inside the edge, because there is no room outside. Everything else has it outside, with a gap of 1. On the ground the ring is `ground.focus`, since copper reaches only 2.7:1 there.

Every node goes through `spoken` in `nodes.rs`, which does nothing in the app and keeps a copy in a test. So a test can read what a whole part says. A scan fails when a role does not go through it.

Tiles, vault marks, group heads of the list, dots and the thread write no node. The second line of the list head is a text: a legend reads as the names and counts of the vaults.

A place in the sidebar says which it is among the places beside it in the same folder, and how deep it stands.

What happens without a key press is read out by itself, once:

| What | How | Part |
|---|---|---|
| Something was copied, and when it is cleared | Politely | `FieldLine::copied`, `Voice::Copied` |
| It was cleared | Politely | `FieldLine::cleared` |
| What became of the first step or the main action | Politely | `FirstStep::said`, `StateLine::told` |
| What is new in the list | Politely | `Voice::News` |
| Saved, or how much a search found | Politely, when the window says so | `Announcement` |
| The question on leaving, and the one before a production system | At once | `EditBar::asks`, `StateLine::asks`, `StateLine::confirms` |
| The count of changes, a line under a field, what is missing, and how strong a rolled password is, once when they change | Politely | `EditBar`, `EditNote`, `EditSays`, `RuleList::says` |
| A failed save | At once | `EditSays::failed`, and `Notice` in the tone `Danger` |
| A sync that needs somebody | At once, when the window says so | `Announcement::at_once` |

`announced` in `nodes.rs` makes such a line. It is a text with a value and a live node, not a node with the role status or alert. AccessKit reads out the value of a live node on a Mac and nothing else, and makes a group of either role. The text must not count down, or VoiceOver would read each second: the parts take the sentence apart from the words with the seconds on the screen, and it says "on the clipboard for 10 seconds" for as long as the copy runs.

A notice of another tone and what the reading view says is missing are read in their place and not by themselves. They stand there from the start, and somebody would hear them with every entry they open. In the editor the same kind of line answers what somebody just did.

## Tokens

New in `design/tokens.json`: `ground.*`, `bg.entry`, `bg.entry.hover`, `entry.line`, `ground.mark.edge`, `ground.selected.focus`, `clipboard.thread.rest`, the sizes `height.list.head` (58), `height.tile.lg` (60) and `radius.tile.lg` (14), and the text styles `secret.lg`, `identifier`, `monogram.lg`, `monogram.md`, `letter.lg` and `letter`. `width.sidebar` is 224.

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
| Editor parts | Every part of the editor in every state, in a wide and a narrow entry |
| Editor, ... | One page for each state of the editor, at 1180 by 760 and at 900 by 600. First the entries of a private person, then those of a consultant. |
| Main window, long names | The parts with long German words, a name of 60 characters, none, an emoji and an Arabic one, in an entry 350, 521, 551 and 601 wide |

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
| A secure note is in the tree only for assistive technology | `the_tree_gets_a_secure_note_only_for_assistive_technology` |
| Two answers are one as large as the other | `neither_answer_is_larger`, `long_labels_stand_below_each_other` |
| The answers stay at the lower edge, cover what is behind them and say how much is hidden | `the_block_stays_at_the_lower_edge`, `the_block_covers_what_is_behind_it`, `what_is_hidden_is_counted` |
| An arrow goes to the other answer and gives none | `an_arrow_answers_nothing` |
| A side has its height, and its tools stay at the first line | `a_side_has_its_height`, `the_tools_of_a_side_stay_at_the_first_line` |
| The line under what differs starts at the same character on both sides | `a_line_runs_under_what_differs`, `the_line_starts_at_its_digit` |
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
| A control answers Return, Space and a click, and one without a handler is no stop | `the_controls_work_from_the_keyboard`, `the_line_of_the_sync_works_from_the_keyboard`, `a_control_without_a_handler_is_no_stop` |
| The focus is always seen | `a_list_without_a_row_to_stand_on_shows_the_focus`, `an_empty_zone_is_no_stop`, `a_hidden_field_shows_its_focus_and_covers_no_tool`, `the_ring_follows_the_input`, `the_search_keeps_the_focus`, `the_focus_stays_on_a_system_that_was_opened` |
| A press reaches what is seen under it | `the_head_that_sticks_keeps_its_clicks`, `a_press_that_leaves_the_chevron_opens_nothing`, `all_of_a_field_takes_a_press` |
| What is cut can be read whole | `a_title_can_be_read_whole`, `a_fact_can_be_read_whole`, `long_words_stay_in_the_button_and_beside_it`, `a_long_kind_keeps_off_the_pick`, `a_legend_leaves_vaults_out_and_crushes_none` |
| Nothing lies on anything else | `a_long_label_takes_more_lines`, `the_lines_end_at_one_edge`, `the_landscape_stands_under_the_label`, `a_notice_keeps_its_sign_beside_the_sentence`, `the_first_step_keeps_its_name`, `the_words_of_a_copy_keep_to_their_room`, `no_column_reaches_into_the_next`, `the_bar_has_room_for_long_words`, `fields_go_on_below_with_their_labels`, `every_word_of_a_row_keeps_its_room`, `a_name_keeps_its_room_at_every_depth` |
| Words give way before they are cut | `the_count_is_never_cut`, `the_question_shows_at_every_width`, `many_kinds_stay_inside_the_head`, `no_line_starts_with_the_dot` |
| A website icon is never drawn larger than it is | `a_website_icon_fills_its_tile_or_stands_on_it` |
| A website without an icon shows its letter, and the globe where there is none | `a_website_has_the_letter_of_its_name`, `a_website_without_an_icon_shows_its_letter` |
| The middle is cut cleanly, and as little of it as possible | `nothing_stands_beside_the_ellipsis`, `a_value_without_its_middle_fills_its_room` |
| The sidebar takes no room from the entry | `the_sidebar_grows_into_free_room_only` |
| The samples of a private person say nothing about work | `a_private_vault_says_nothing_about_work` |
| From reading to editing only the fields come up, all by the same amount, and nothing moves sideways | `only_the_fields_come_up_when_somebody_starts_to_edit`, `a_value_stays_where_it_was`, `a_line_is_as_high_as_one_that_is_read`, `a_sentence_moves_nothing` |
| One change can be taken back | `the_arrow_takes_one_change_back`, `the_tools_of_two_fields_are_apart` |
| What was removed says what becomes of it, in its place | `a_removed_field_leaves_its_line` |
| The number of a card has groups of four, and any other is shown as it was typed | `the_number_of_a_card_has_groups_of_four`, `the_number_of_a_card_shows_in_groups`, `the_number_of_a_card_is_read_in_groups` |
| Typed text fades instead of being cut, and nothing measures a hidden secret | `a_long_text_fades_until_somebody_is_in_it`, `the_input_of_the_caller_fades_as_well` |
| The die is quick, and still where it has to be | `the_die_rolls`, `the_die_is_still_near_production` |
| A list has one mark and keeps its keys to itself | `one_mark_for_the_keys_and_the_pointer`, `the_keys_of_a_list`, `a_list_leaves_the_keys_of_the_window` |
| A list has room in the entry | `an_entry_makes_room_for_its_list` |
| The kinds end with the fields below them | `the_words_end_with_the_fields` |
| The rule for SAP GUI is there for an SAP system only | `sap_gui_is_for_sap_systems` |
| The editor takes no color from the ground | `the_editor_takes_nothing_from_the_ground` |
| A copy moves nothing | `a_copy_does_not_move_the_lines`, `a_shown_secret_does_not_move_when_it_is_copied`, `the_state_line_moves_nothing` |

Each of these was made to fail once by taking its rule out:

| Taken out | Fails |
|---|---|
| `assistive` as a condition for a shown secret in the tree | `the_tree_gets_a_secret_only_while_it_shows_to_assistive_technology` |
| A shown secret kept out of the name | `the_tree_gets_a_secret_only_while_it_shows_to_assistive_technology` |
| "hidden" in the name of a hidden secret | `a_hidden_secret_says_no_length` |
| Only a secret line takes a secret | `another_line_keeps_no_secret` |
| No tooltip for a shown secret | `only_a_value_everybody_may_see_has_a_tooltip`, `a_line_cannot_be_printed` |
| No `Debug` for a line | `a_line_cannot_be_printed` |
| `assistive` as a condition for a secure note in the tree | `the_tree_gets_a_secure_note_only_for_assistive_technology` |

## Limits

- The vault keeps a website icon with at most 64 pixels to a side. That fills the tile of a row, but not the large tile on a Retina display, which has 120. There the icon stands in the middle of the tile with round corners of its own. No icon is drawn larger than it is, as `SECURITY.md` says. With 128 pixels in the vault the large tile would be filled without a change here.
- GPUI breaks a line of text by the widths of single letters, so now and then one word earlier than a browser. The Kit's input for several lines keeps room for the caret at the right edge and breaks earlier still.
- GPUI makes the box of a text a whole number of points wide and begins the text at its left. Words that end at an edge take `ends_at_edge`, and so does a `QuietVerb` that ends a line; without it the last letter ends up to a point before the edge.
- The rows of the list are plain children. A list that draws only the rows it shows is up to the window; `EntryList::more` and `EntryList::sticky` are there for it.
