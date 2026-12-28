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

- PNG and ICO only, by their first bytes. JPEG, GIF, BMP, WebP and SVG are not read. What is read of an ICO stands [below](#icons-in-ico-files).
- At most 256 KiB and 512 pixels on a side, in an ICO of the picture that is read. Both are checked before anything is decoded, the size from the header, and the decoded picture has to have the size the header stated.
- The decoder gets only the chunks the picture is made of: header, palette, transparent colors, pixels, end. A palette has to be a list of 1 to 256 colors with 3 bytes each. On any other length the PNG decoder panics, and a panic ends the app: a vault with such an icon could not be opened. A second header, palette or list of transparent colors needs no rule here: before the pixels the decoder refuses it without making room for one, and behind the pixels it reads nothing. A color profile, a text or an animation frame is packed data of its own. A profile that inflates to 63 MiB fits into 64 KB; before it was cut out, one such icon took 99 MiB of memory and 6 ms, and now it takes what any icon of its size does.
- The icons of a vault share a budget (`MAX_COST`). An icon costs 512, its bytes and one more for every 4 pixels, and together they may cost 16 MiB (16,777,216). Icons of 128 pixels and 8 KB fit 1,300 times, so a vault with a thousand ordinary icons shows them all, and no more than 33,000 are decoded, however small they are. An icon that no longer fits is not drawn, a cheaper one behind it still can be, and the same ones show after every change. An icon many entries share counts once and is hashed once.
- What the budget comes to at worst was measured on an M3 Pro with whole vaults made to be slow. PNGs whose packed data is thousands of empty blocks, each with a table of codes to set up, took 5.7 seconds. No encoder has a reason to write such data. Without that trick the slowest vault took one second, full of small interlaced PNGs with filtered rows, the slowest of 23,000 kinds of PNG and BMP. A vault is opened in the background, and that is where its icons are decoded.
- The icons a merge brings in are decoded in the background too, in the task that saves the merged vault. `VaultDocument::replace_database` takes a `DecodedDatabase` and nothing else, so no merge can reach a session before its icons are decoded: not into the open vault, a parked one or one whose lock waits for the save, and not when the save failed and the merge is kept for another try. Icons that were there before are not decoded again. "Discard changes and lock" stops the decoding before the next icon, and nothing is saved or put in place then. When the vault was changed in the meantime the merge is not put in place, as before, and its icons go with it.
- A snapshot is built after every change, and each time the icons are looked at again. It hashes no more than 64 MiB of them, which takes 0.15 seconds, and each icon counts 512 bytes on top, before anything of it is read. So neither one large icon under thousands of ids nor any number of tiny or broken ones can slow each change down.
- The image that is drawn is written new from the decoded pixels, with at most 64 pixels on its longest side. The bytes of the vault do not reach the drawing code.
- `CustomIcon` draws it as large as it is on the display or smaller, never larger, and it stands next to the title, never in its place. An icon whose shorter side would be under 12 points is not drawn, or under three quarters of a place smaller than 16 points, and neither is one without a visible pixel. A tile whose icon is not drawn is the same as one without an icon.

The main window's list, the entry's details and the icon picker use the same decoder. What it does not take is not drawn: the panel shows the glyph, the main window the letter it shows for an entry without an icon. The entry keeps the icon in the file.

"Download favicons" goes through the same check and stores the file as it came. Of 90 sites tried on 23 December 2026, the icon service had an icon for 83: an ICO for 53, a PNG for 28, a GIF and a WebP. 71 of them are stored, all of the PNGs and 43 of the ICOs. The other ten ICOs hold pictures with a palette. Five of the ICOs that are stored have 16 pixels, which is too small to be drawn on a Retina display.

### Icons in ICO files

An ICO holds one or more pictures, often the same one in several sizes, behind a directory of them. A small parser in `src/custom_icon.rs` reads it, in safe Rust and without a new dependency:

- The whole directory has to make sense, also the lines of pictures that are not read: at most 32 pictures, each inside the file, behind the directory and clear of the others. This is checked without allocating anything.
- One picture is read, the best one for 64 pixels: the smallest that is at least that large, else the largest. At one size it is one with 32 bits, else one with 24, else one whose bits the directory leaves at 0, as it often does for a PNG. Any other number comes last, because a BMP with it is not read. The directory decides which. If that picture is broken or of a kind that is not read, the entry has no icon, whatever the others are.
- The picture has the size the directory gives for it. A 0 there stands for 256 and more.
- It is a PNG, which then goes the way of any PNG with all of the limits above, or an uncompressed BMP with 32 or 24 bits a pixel, a header of 40 bytes, no palette and its rows from the bottom up. All of its rows have to be there. Everything else is refused, cursors too.
- An ICO costs the budget 512, all of its bytes and the pixels of the picture that is read. One with 16, 32 and 48 pixels in 32 bits has 15 KB, and a thousand of them fit. Of ICOs with a BMP of 64 pixels 900 fit, and of 128 pixels 230.

Whether a pixel of a BMP shows is up to its alpha or to the mask, which has one bit for each pixel. If any pixel has an alpha, the alphas count and the mask doesn't: in many files it is empty, and some leave it out. If no pixel has one, the program that wrote the file knew of no alpha, and the mask decides, as it does with 24 bits. A picture that needs the mask and has none is refused, and so is one whose pixels are all zeros, which is an empty picture and not a black square. The bytes a row is filled up with don't count.

These rules were checked on 129 different ICO files, 107 from public websites and 22 that came with installed programs, with 340 pictures in them:

| Best picture for 64 pixels | From websites | Read |
|---|---|---|
| BMP, 32 bits | 72 | yes |
| PNG | 9 | yes |
| BMP, 24 bits | 4 | yes |
| BMP with a palette (1, 4 or 8 bits) | 22 | no |

No picture in these files breaks a rule of the directory, and all of the BMPs have the plain header of 40 bytes. None of the 236 pictures with 32 bits lacks its alpha, and neither does any in 15 more files from older websites, so for that case the rule rests on the format, on what the decoders of Chromium and Firefox do, and on the 24-bit pictures: without the mask, the icons of keepass.info and IKEA are black where they should be transparent. Pictures with 24 bits are rare, and three of the four are 16 pixels wide, which is too small for a Retina display. They are read because the mask is read anyway, and then only the width of a pixel is different.

## Field card

`FieldCard` is one value of the preview: the label with its keys, the value below, the copy glyph at the right. The whole card is one button that copies, with one node for VoiceOver ("Copy password", "Hidden") and one stop for Tab, so the glyph is no button of its own.

There is a constructor for each value: `user`, `password`, `code` and `address`. `password` and `code` take no value, so neither can reach the screen or the accessibility tree through a card; it draws dots, and the code its ring and seconds. An address with a user name and a password in it (`https://user:password@host`) is shown without the password, also when the password holds a `/`, `?` or `#` that should have been escaped. No browser opens such an address, so everything up to the last `@` counts as the password. When a browser would open it and an `@` follows further on, the card shows the host the browser goes to and an ellipsis for the rest. The host is drawn apart from what follows it, which is cut off first; a host wider than the card is shortened in its middle, so that its end, which says where it leads, stays. `https://` is not drawn; any other scheme is. Assistive technology gets the address with its scheme. The keys are the caller's, `shortcut(keys)`.

## Action bar and action list

`ActionBar` is one line of 44 points. At the left stands what Return does, or in its place a question, what it waits for, an open decision or what failed; at the right "Actions" with its keys, and before it "Clear now" while a copy is on the clipboard. Between them is room for one short status. When it gets tight a status that only adds something, such as "2 identical matches", gives way first. One that says what just happened is set with `news(true)`: it stays whole and the action gives way. The sentence says itself what it can do without (`Shortcut::gives_way`): `FittedText` draws a line that fits its room by shortening the parts it is given, in their order, a name in its middle and an address at its end, each down to one letter, and only then the whole. A line that shrinks to its content leaves an address the person in front of the `@`. The second line of a row and the user name on a card are drawn by it too. `page_notice` draws a notice on a page of the panel with the glyph and the color it has in the bar. A question (`BarNotice::Asks`) has its sentence in ochre and semibold and what it is about behind it in the quiet color; the sentence is never cut, the rest gives way like any other. What failed, a question and what is news are live texts (`Announced`), which VoiceOver reads out by itself. `ActionBar::said` counts what was said, so the same words said once more are read out once more. Only the sentence at the left is semibold; the status and the two buttons are in the regular weight.

`Actions::on(surface, ctx)` reads the command table (`src/app/registry`) and keeps the selection; `ActionList` draws it. The entry's actions come first, the app's below a line. `Actions::press` takes the arrow keys, Return and Escape and says what to do. Closing the window is not listed. The list is as high as its rows, up to ten; with more it shows nine and a half. In a lower box it scrolls too, and it keeps the selected row in view. What the table hides is not listed. A command that asks before it acts on a production system stands there like any other; the question comes in the bar.

None of the parts binds a key or knows one. They show the keys they are given, or those of the command table.

## Rows on a page

`PageRows` are the rows on a page that stands in the place of an empty list, such as one for each other vault. They are 320 points wide and as high as a compact row, all alike whatever their words are, with a glyph and a label that gets shorter where it says it may (`FittedText`). The one Return takes has the color of a selected result. As with the results, the keyboard stays in the search field: the rows are a list box, the selected one is its active descendant and has what the page says as its description, so VoiceOver says why it is there. The search group says none of it then, or it would be heard twice. Under the action list their room stays empty. They report their first frame to the same `ResultsDrawn` as a list does, for the 300 ms that Return waits.

## Thread and flash

`CopyThread` is a line of 2 points in copper whose length is the share of the time a copy has left. When the copy is cleared the whole line takes the color of success for 1.5 seconds. `CopyClock` (`src/app/services/copy_clock.rs`) follows the clipboard service and tells the view when to draw: at most twelve times a second while a copy counts down, and never without one, as it then has no timer. Once a second it asks the service whether the copy is still the newest thing on the clipboard, by the change count alone; if something else was copied, the thread goes away without the color of success. A copy that is kept has no thread and no timer. `CopyClock::shown` asks the service each time it is called and answers for the thread and for "Clear now" at once, so both are right whenever the panel is drawn, as it is when it opens or comes to the front. A copy that is kept has the button and no thread. A click on the thread clears the copy.

In the panel the thread lies on the line under the search and takes no room of its own.

The flash after a copy is a color, `flash.copy.bg`, on the row and on the value or the card, held for 120 ms (`motion::HOLD_COPY_FLASH`). Nothing moves or fades, so it shows after a key press and with Reduce Motion too. Before, there was none after a key press. On it every word of the row and of the card is in `text.primary`, 11.5:1 in light and 7.4:1 in dark, and at least 7:1 with increased contrast: `text.tertiary` had 4.0:1 and 2.8:1, `text.secondary` 3.5:1 in dark, and the ochre of a production system 3.8:1 in light (`the_words_and_the_tick_show_on_the_color_of_a_copy`).

## Tokens

New in `design/tokens.json`: `prd.chip.border`, `tile.border`, `tile.sid.*`, `tile.icon.bg`, `tile.prd.*`, `flash.copy.bg`, `card.*`, `panel.footer.bg`, `action.selected.bg`, the text style `Monogram`, and the sizes `height.tile` (32), `height.row.panel` (48), `height.panel.footer` (44), `height.action` (28), `height.panel` (468), `width.panel` (720), `width.panel.preview` (316) and `width.actions` (284). The elevations `raised` and `floating` have a line in `border.separator` with increased contrast, which is 3:1 on every surface; the light line they have in dark is 1.3:1 against the list. Gone are the compact sizes of tile and panel row and the tokens they and the old flash used.

## Tests

| Rule | Test |
|---|---|
| Too many bytes or pixels are refused before decoding | `an_oversized_icon_is_refused_before_it_is_decoded` |
| Nothing but the picture reaches the decoder | `only_the_picture_reaches_the_decoder` |
| A palette the decoder would panic on is refused | `a_png_with_a_broken_list_of_colors_is_refused` |
| A second header, palette or list of transparent colors does no harm | `a_chunk_that_is_there_twice_does_no_harm` |
| A merge decodes its new icons in the background, on every way into a session, and the known ones not at all | `a_silent_merge_decodes_new_icons_in_the_background`, `a_decided_merge_decodes_new_icons_in_the_background`, `a_merge_into_a_parked_vault_decodes_new_icons_in_the_background`, `a_merge_into_a_locked_vault_decodes_new_icons_in_the_background`, `a_merge_kept_for_another_save_decodes_new_icons_in_the_background` |
| Its icons are decoded before its file is written | `the_icons_of_a_merge_are_decoded_before_its_file_is_written` |
| "Discard changes and lock" stops it before the next icon | `discarding_a_merge_stops_decoding_its_icons`, `a_merge_stopped_halfway_is_not_installed`, `an_abort_stops_the_decoding_before_the_next_icon` |
| It decodes the icons the vault then shows and no others | `a_merged_database_has_the_icons_its_document_shows` |
| A change made while a merge is saved is kept | `a_change_during_a_merge_is_kept` |
| The icons of a vault share a budget | `the_icons_of_a_vault_share_a_budget`, `only_so_many_bytes_are_hashed_for_a_snapshot`, `only_so_many_refused_icons_are_looked_at_for_a_snapshot`, `an_icon_many_entries_share_is_looked_at_once` |
| PNG and ICO only | `other_formats_are_not_read` |
| Of an ICO one picture, the best for 64 pixels, and no other one when it is broken | `the_best_picture_of_an_ico_is_read_and_no_other`, `an_ico_is_decoded_and_kept_small` |
| A picture in an ICO is a PNG with the limits of any PNG, or a plain BMP | `a_png_in_an_ico_has_the_limits_of_any_png`, `an_ico_holds_plain_pictures_only`, `an_oversized_picture_in_an_ico_is_refused_before_it_is_decoded` |
| A directory that points outside, overlaps or overflows is refused | `a_directory_that_lies_is_refused` |
| No panic on damaged data: every truncation of four ICO files, 12,000 ICO files with random changes, and 12,000 PNGs with random changes and right checksums, half of them in an ICO | `a_damaged_ico_is_an_icon_or_none`, `a_damaged_png_with_right_checksums_is_an_icon_or_none` |
| The mask counts when no pixel has an alpha | `the_mask_stands_in_for_an_alpha_that_is_missing` |
| "Download favicons" stores only what the decoder takes | `only_an_icon_the_decoder_takes_is_kept` |
| Broken data and an empty picture give no image | `a_broken_png_is_refused`, `a_picture_without_a_visible_pixel_is_no_icon` |
| One decoder | `no_other_code_builds_an_image_from_bytes` |
| Never larger than it is | `an_icon_is_drawn_no_larger_than_it_is` |
| Only a production system is ocher, tile and chip with an edge | `only_a_production_system_is_ochre`, `only_a_production_chip_has_an_edge` |
| A neutral chip keeps its shape on a selected row | `a_neutral_chip_keeps_its_shape_on_a_selected_row`, `the_chip_knows_whether_its_row_is_selected` |
| What floats has an edge with increased contrast | `a_floating_surface_has_an_edge_with_increased_contrast` |
| No outline on the selection | `the_selection_is_a_surface_without_an_outline` |
| A card is one button, a secret has no value | `a_card_is_one_button_named_after_what_it_copies`, `a_secret_shows_as_dots_and_has_no_value`, `an_address_is_shown_without_a_password_in_it` |
| An address shows where it leads | `an_address_shows_its_host_apart`, `the_host_of_a_long_address_stays_in_view` |
| An address keeps the person, the bar its client and user | `an_address_keeps_the_person`, `an_address_in_the_second_line_loses_its_end`, `the_parts_give_way_in_their_order` |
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
| Its words can be read, in every look | `the_words_of_a_card_that_was_copied_can_be_read`, `the_words_of_a_row_that_was_copied_can_be_read`, `the_words_and_the_tick_show_on_the_color_of_a_copy` |

Each of these was made to fail once by taking its rule out:

| Taken out | Fails |
|---|---|
| the byte limit | `an_oversized_icon_is_refused_before_it_is_decoded`, `an_oversized_picture_in_an_ico_is_refused_before_it_is_decoded`, `icons_are_decoded_once_and_dropped_with_their_entry` |
| the pixel limit | `an_oversized_icon_is_refused_before_it_is_decoded`, `an_oversized_picture_in_an_ico_is_refused_before_it_is_decoded`, `a_png_in_an_ico_has_the_limits_of_any_png` |
| the chunks cut out before decoding | `only_the_picture_reaches_the_decoder`, `a_png_in_an_ico_has_the_limits_of_any_png`, and the two tests of a palette, which is checked on the way |
| the length of a palette | `a_png_with_a_broken_list_of_colors_is_refused`, `a_damaged_png_with_right_checksums_is_an_icon_or_none` |
| the budget for all icons, the 512, the bytes or the pixels in the cost of one | `the_icons_of_a_vault_share_a_budget` |
| the 512 for each icon that is looked at, or counting them only once an icon is not refused | `only_so_many_refused_icons_are_looked_at_for_a_snapshot` |
| decoding a merge's icons in the background | the five `..._decodes_new_icons_in_the_background` |
| the same on a single way: open or decided, parked, locked, kept for another save | the test of that way, for the open vault two |
| the icons known before the merge | all of the five but `a_decided_merge_decodes_new_icons_in_the_background`, where none was known that still shows |
| decoding before the file is written | `the_icons_of_a_merge_are_decoded_before_its_file_is_written` |
| asking before each icon whether the save was aborted, dropping what was decoded by then | the three tests of "Discard changes and lock" |
| leaving out the save after that | `discarding_a_merge_stops_decoding_its_icons`, `a_merge_stopped_halfway_is_not_installed` |
| only the icons the vault shows | `a_merged_database_has_the_icons_its_document_shows` |
| the check for a change in the meantime | `a_change_during_a_merge_is_kept` |
| PNG and ICO only: a JPEG handed to GPUI as before, a cursor read as an ICO | `other_formats_are_not_read` |
| in the directory of an ICO: the number of pictures, the start behind the directory, the sum of start and length in 64 bits, the overlap, the size it gives | `a_directory_that_lies_is_refused` |
| in the directory of an ICO: the end inside the file | `a_directory_that_lies_is_refused`, `a_damaged_ico_is_an_icon_or_none` |
| the order of the pictures: at least 64 pixels first, at one size 32 bits, then 24, then 0 | `the_best_picture_of_an_ico_is_read_and_no_other` |
| in the header of a BMP: its length, the compression, the palette, the doubled height | `an_ico_holds_plain_pictures_only` |
| the mask for a missing alpha, nothing but zeros as an empty picture, also with other bytes at the end of the rows | `the_mask_stands_in_for_an_alpha_that_is_missing` |
| the decoder's word on what "Download favicons" stores | `only_an_icon_the_decoder_takes_is_kept` |
| the size of the icon as a limit to its size on the screen | `an_icon_is_never_drawn_larger_than_it_is`, `an_icon_is_drawn_no_larger_than_it_is` |
| the password cut out of an address | `an_address_is_shown_without_a_password_in_it` |
| no value on the password card | `a_card_is_one_button_named_after_what_it_copies`, `a_secret_shows_as_dots_and_has_no_value` |
| the check that a copy is still ours | `a_replaced_copy_is_told_apart_from_a_cleared_one`, `the_thread_goes_when_something_else_is_copied` |

## Limits

- An icon with dark lines on a transparent ground is hard to see on the dark tile.
- An ICO whose best picture has a palette of 2, 16 or 256 colors is not read, so its entry shows the glyph. That is a fifth of the ICO files tried.
- An icon of 16 pixels is read, and "Download favicons" stores it, but on a Retina display it is not drawn: it would be 8 points large, and below 12 the glyph or the letter says more. Since the entry then has an icon, a later download leaves it alone.
- What a change in the vault itself brings in is still decoded on the main thread: the icon of a download, and those that did not fit into the budget until other entries were deleted for good. With ordinary icons that is not noticed.
- An address with a port and an `@` behind it, as in `https://portal.example:8443/@team`, is cut off before the port on the card. A password that starts with a number and a `/` looks just the same (`https://nora:2026/34@host.example`). The copy is the whole address.
- The thread's end color switches on and off. A fade would draw at the rate of the display.
- The old main window has no thread; it keeps its countdown pill.
