# P1a.33 a: Parts of the new quick access panel

The parts the next layout of the quick access panel is put together from, each finished in every state and shown in the design gallery: the tile, the row of 48 points, the field card, the action bar, the action list and the copper thread. The panel is built from them now: how it puts them together and what they do there is in [p1a-10-quick-access.md](p1a-10-quick-access.md).

## Tile and row

`Tile` is 32 by 32 points with a radius of 8.

| Entry | Tile |
|---|---|
| SAP system with a recognized id | the id in the mono font, `Tile::monogram`, which takes a `Sid` and so never letters from a title |
| SAP system without one, remote access, server, note | the glyph of its kind |
| Login with a website | the icon the vault holds for it, else the globe, `Tile::website` |
| Any other entry | a key |
| Production system | either of the first two in the colors of the production chip with an ocher edge |

The entry kinds know SAP systems, remote access and web logins. The panel tells more apart among the last: an entry with a text and nothing else is a note, and one without a website is no login. A server has its glyph, but nothing recognizes one yet.

The chip of a production system has the ocher edge of the tile. Its surface alone is 1.04:1 against a selected row in light and 1.07:1 in dark, so on the row Return acts on the mark would be loose letters. A neutral chip, such as QAS and DEV, has the same problem there and takes the surface of the selected tile.

The panel's row, `RowDensity::Panel48`, is 48 points high in every case: the tile, the title, one second line, and at the right the role of an SAP system as a word (`Row::role_mark`), the vault badge and the keys that select the row, all at the height of the middle, so that the words stand under one another and next to the keys. Beside the title the word stood higher than the keys, and the end of the row looked uneven. Ocher is for production alone. The panel shows no chip. The selection is a surface in soft copper without an outline. The keyboard focus is in the search field above the list, whose caret shows it, so the list has no ring of its own. With increased contrast the selected row has an edge. While the action list is open the arrow keys move in it, so the panel draws its selected row with `Row::focused(false)`, on the neutral surface: two copper rows side by side would not say which one the keys move. The row of 28 points in the main window's list has no room for a tile and shows the glyph alone.

## Icons from the vault

An icon in a vault is data some other program wrote, and in a shared vault someone else picked it. `src/custom_icon.rs` is the only code that makes an image of it:

- PNG only, by its signature and first chunk. JPEG, ICO, GIF, BMP, WebP and SVG are not read.
- At most 256 KiB and 512 pixels on a side. Both are checked before anything is decoded, the size from the header, and the decoded picture has to have the size the header stated.
- The decoder gets only the chunks the picture is made of: header, palette, transparent colors, pixels, end. A color profile, a text or an animation frame is packed data of its own. A profile that inflates to 63 MiB fits into 64 KB; before it was cut out, one such icon took 99 MiB of memory and 6 ms, and now it takes what any icon of its size does.
- The icons of a vault share a budget (`MAX_COST`). An icon costs its bytes and one more for every 16 pixels, and together they may cost 16 MiB. Icons of 128 pixels and 8 KB fit 1,800 times; at the very worst the budget is about 0.8 seconds of decoding. An icon past it is not drawn, and the same ones show after every change. An icon many entries share counts once and is hashed once. No more than 64 MiB are hashed for a snapshot, which is built after every change, so a vault that holds one large icon under thousands of ids can't slow each change down.
- The image that is drawn is written new from the decoded pixels, with at most 64 pixels on its longest side. The bytes of the vault do not reach the drawing code.
- `CustomIcon` draws it as large as it is on the display or smaller, never larger, and it stands next to the title, never in its place. An icon whose shorter side would be under 12 points is not drawn, or under three quarters of a place smaller than 16 points, and neither is one without a visible pixel. A tile whose icon is not drawn is the same as one without an icon.

The main window's list, the entry's details and the icon picker use the same decoder. What it does not take is not drawn: the panel shows the glyph, the main window the letter it shows for an entry without an icon. The entry keeps the icon in the file.

"Download favicons" goes through the same check. The icon service answers for many sites with an ICO, which is no longer stored: of five sites tried on 23 December 2026, three answered with an ICO, one with a PNG and one with nothing.

## Field card

`FieldCard` is one value of the preview: the label with its keys, the value below, the copy glyph at the right. The whole card is one button that copies, with one node for VoiceOver ("Copy password", "Hidden") and one stop for Tab, so the glyph is no button of its own.

There is a constructor for each value: `user`, `password`, `code` and `address`. `password` and `code` take no value, so neither can reach the screen or the accessibility tree through a card; it draws dots, and the code its ring and seconds. An address with a user name and a password in it (`https://user:password@host`) is shown without the password, also when the password holds a `/`, `?` or `#` that should have been escaped. No browser opens such an address, so everything up to the last `@` counts as the password. When a browser would open it and an `@` follows further on, the card shows the host the browser goes to and an ellipsis for the rest. The host is drawn apart from what follows it, which is cut off first; a host wider than the card is shortened in its middle, so that its end, which says where it leads, stays. `https://` is not drawn; any other scheme is. Assistive technology gets the address with its scheme. The keys are the caller's, `shortcut(keys)`.

## Action bar and action list

`ActionBar` is one line of 44 points. At the left stands what Return does, or in its place a question, what it waits for, an open decision or what failed; at the right "Actions" with its keys, and before it "Clear now" while a copy is on the clipboard. Between them is room for one short status. When it gets tight a status that only adds something, such as "2 identical matches", gives way first. One that says what just happened is set with `news(true)`: it stays whole and the action gives way. The sentence says itself what it can do without (`Shortcut::gives_way`): `FittedText` draws a line that fits its room by shortening the parts it is given, in their order, a name in its middle and the part of an address before the `@` at its end, each down to one letter, and only then the whole. The second line of a row and the user name on a card are drawn by it too. `page_notice` draws a notice on a page of the panel with the glyph and the color it has in the bar. A question (`BarNotice::Asks`) has its sentence in ochre and semibold and what it is about behind it in the quiet color; the sentence is never cut, the rest gives way like any other. What failed, a question and what is news are live texts (`Announced`), which VoiceOver reads out by itself. `ActionBar::said` counts what was said, so the same words said once more are read out once more. Only the sentence at the left is semibold; the status and the two buttons are in the regular weight.

`Actions::on(surface, ctx)` reads the command table (`src/app/registry`) and keeps the selection; `ActionList` draws it. The entry's actions come first, the app's below a line. `Actions::press` takes the arrow keys, Return and Escape and says what to do. Closing the window is not listed. The list is as high as its rows, up to ten; with more it shows nine and a half. In a lower box it scrolls too, and it keeps the selected row in view. What the table hides is not listed. A command that asks before it acts on a production system stands there like any other; the question comes in the bar.

None of the parts binds a key or knows one. They show the keys they are given, or those of the command table.

## Thread and flash

`CopyThread` is a line of 2 points in copper whose length is the share of the time a copy has left. When the copy is cleared the whole line takes the color of success for 1.5 seconds. `CopyClock` (`src/app/services/copy_clock.rs`) follows the clipboard service and tells the view when to draw: at most twelve times a second while a copy counts down, and never without one, as it then has no timer. Once a second it asks the service whether the copy is still the newest thing on the clipboard, by the change count alone; if something else was copied, the thread goes away without the color of success. A copy that is kept has no thread and no timer. `CopyClock::shown` asks the service each time it is called and answers for the thread and for "Clear now" at once, so both are right whenever the panel is drawn, as it is when it opens or comes to the front. A copy that is kept has the button and no thread. A click on the thread clears the copy.

In the panel the thread lies on the line under the search and takes no room of its own.

The flash after a copy is a color, `flash.copy.bg`, on the row and on the value or the card, held for 120 ms (`motion::HOLD_COPY_FLASH`). Nothing moves or fades, so it shows after a key press and with Reduce Motion too. Before, there was none after a key press.

## Tokens

New in `design/tokens.json`: `prd.chip.border`, `tile.border`, `tile.sid.*`, `tile.icon.bg`, `tile.prd.*`, `flash.copy.bg`, `card.*`, `panel.footer.bg`, `action.selected.bg`, the text style `Monogram`, and the sizes `height.tile` (32), `height.row.panel` (48), `height.panel.footer` (44), `height.action` (28), `height.panel` (468), `width.panel` (720), `width.panel.preview` (316) and `width.actions` (284). The elevations `raised` and `floating` have a line in `border.separator` with increased contrast, which is 3:1 on every surface; the light line they have in dark is 1.3:1 against the list. Gone are the compact sizes of tile and panel row and the tokens they and the old flash used.

## Tests

| Rule | Test |
|---|---|
| Too many bytes or pixels are refused before decoding | `an_oversized_icon_is_refused_before_it_is_decoded` |
| Nothing but the picture reaches the decoder | `only_the_picture_reaches_the_decoder` |
| The icons of a vault share a budget | `the_icons_of_a_vault_share_a_budget`, `only_so_many_bytes_are_hashed_for_a_snapshot`, `an_icon_many_entries_share_is_looked_at_once` |
| PNG only | `other_formats_are_not_read` |
| Broken data and an empty picture give no image | `a_broken_png_is_refused`, `a_picture_without_a_visible_pixel_is_no_icon` |
| One decoder | `no_other_code_builds_an_image_from_bytes` |
| Never larger than it is | `an_icon_is_drawn_no_larger_than_it_is` |
| Only a production system is ocher, tile and chip with an edge | `only_a_production_system_is_ochre`, `only_a_production_chip_has_an_edge` |
| A neutral chip keeps its shape on a selected row | `a_neutral_chip_keeps_its_shape_on_a_selected_row`, `the_chip_knows_whether_its_row_is_selected` |
| What floats has an edge with increased contrast | `a_floating_surface_has_an_edge_with_increased_contrast` |
| No outline on the selection | `the_selection_is_a_surface_without_an_outline` |
| A card is one button, a secret has no value | `a_card_is_one_button_named_after_what_it_copies`, `a_secret_shows_as_dots_and_has_no_value`, `an_address_is_shown_without_a_password_in_it` |
| An address shows where it leads | `an_address_shows_its_host_apart`, `the_host_of_a_long_address_stays_in_view` |
| An address keeps its domain, the bar its client and user | `an_address_keeps_its_domain_whole`, `an_address_in_the_second_line_gives_way_before_its_domain`, `the_parts_give_way_in_their_order` |
| The role is a word at the end of the row | `the_role_is_a_word_at_the_end_of_the_row` |
| What comes up by itself is read out | `what_failed_and_what_just_happened_are_read_out`, `the_same_words_are_read_out_again` |
| The bar stays on one line and nothing lies over its buttons | `the_bar_stays_one_line_and_the_status_gives_way_first`, `the_seconds_go_as_a_whole`, `news_never_lies_over_the_buttons`, `an_action_never_lies_over_the_buttons` |
| A question is never cut | `a_question_stays_whole_and_what_it_is_about_gives_way`, `the_log_does_not_say_what_a_question_is_about` |
| The list is the command table | `the_rows_are_the_command_table`, `the_arrows_move_and_return_runs`, `closing_the_window_is_not_in_the_list`, `without_an_entry_the_first_row_is_a_new_one`, `a_production_system_has_the_same_rows` |
| The list scrolls to its row where it has no room | `a_list_without_room_scrolls_to_its_row` |
| What just happened is never cut | `news_stays_whole_and_the_action_gives_way`, `a_notice_on_a_page_is_the_one_of_the_bar` |
| "Clear now" only for a copy that is still there | `the_thread_goes_when_something_else_is_copied`, `clear_now_goes_when_a_kept_copy_is_replaced` |
| At most twelve redraws a second, none without a copy | `the_thread_is_drawn_twelve_times_a_second_at_most_and_never_when_idle` |
| The flash lasts 120 ms, also after a key and with Reduce Motion | `a_copy_flashes_after_a_key_and_with_reduce_motion_too` |

Each of these was made to fail once by taking its rule out:

| Taken out | Fails |
|---|---|
| the byte limit | `an_oversized_icon_is_refused_before_it_is_decoded`, `icons_are_decoded_once_and_dropped_with_their_entry` |
| the pixel limit | `an_oversized_icon_is_refused_before_it_is_decoded` |
| the chunks cut out before decoding | `only_the_picture_reaches_the_decoder` |
| the budget for all icons | `the_icons_of_a_vault_share_a_budget` |
| PNG only: JPEG and ICO handed to GPUI as before | `other_formats_are_not_read` |
| the size of the icon as a limit to its size on the screen | `an_icon_is_never_drawn_larger_than_it_is`, `an_icon_is_drawn_no_larger_than_it_is` |
| the password cut out of an address | `an_address_is_shown_without_a_password_in_it` |
| no value on the password card | `a_card_is_one_button_named_after_what_it_copies`, `a_secret_shows_as_dots_and_has_no_value` |
| the check that a copy is still ours | `a_replaced_copy_is_told_apart_from_a_cleared_one`, `the_thread_goes_when_something_else_is_copied` |

## Limits

- An icon with dark lines on a transparent ground is hard to see on the dark tile.
- An address with a port and an `@` behind it, as in `https://portal.example:8443/@team`, is cut off before the port on the card. A password that starts with a number and a `/` looks just the same (`https://nora:2026/34@host.example`). The copy is the whole address.
- The thread's end color switches on and off. A fade would draw at the rate of the display.
- The old main window has no thread; it keeps its countdown pill.
