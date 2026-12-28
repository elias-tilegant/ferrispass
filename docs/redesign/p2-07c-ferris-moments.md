# Ferris in the main window, and the good night on the lock screen

Ferris gets five small moments: one on the lock screen, which the app shows today, and four for the pages of the new main window that would otherwise be empty. Next to them stand two small drawings of 16 points, the chest that locks everything and the die that rolls a password. This page says what there is, where Ferris may appear and where he never does, and how to add a scene.

The parts are in the design system. Until the pages of the new main window are built, only the ride on the lock screen shows in the app. The rest is on the page "Ferris" of the design gallery (`cargo run --example design_gallery`), where every scene can be set off by hand.

## What there is

| Scene | Where it belongs | Still picture | What sets it off |
|---|---|---|---|
| `FerrisMoment::back_to_where_you_were(id, holds)` | no entry is selected | on his chest, with the kind of thing used last in his claw: `Holds::Plug` for a VPN, `Holds::Globe` for a website, `Holds::Key` for anything else | his eyes follow the pointer over the sheet, 120 ms for each turn; a click on him and he waves twice, 640 ms |
| `FerrisMoment::turned_in(id)` | the same page from 21:00 to 5:00 | asleep on the chest, without a breath | the pointer near him: the eye on that side opens, looks for a second and a half, and shuts. Then he is left alone for five seconds |
| `FerrisMoment::upside_down(id)` | a search found nothing, and every vault is open | the empty chest over his head, a moth beside it | the pointer on him: he shakes the chest, and the moth flies a loop, 1200 ms |
| `FerrisMoment::made_room(id)` | a new vault without an entry | the chest stands open, his pillow and his mug outside, the key in his claw | 500 ms after a click has led to the page, once for each vault, and the pointer on him: two waves, 640 ms |
| `FerrisMoment::star_is_taken(id)` | there are no favorites yet | a starfish on his head | the pointer on him: the star wobbles, 640 ms |
| `FerrisMoment::welcome(id)` | the welcome of the first start, on the ground of its window | on his chest, with the key | half a second after the window has come to the front, once, and the pointer on him: two waves, 640 ms |
| `FerrisMoment::glad(id)` | the last page of the first start, once there is a vault | both claws up, the key in one, eyes that laugh | a click that led to the page: he hops twice, 900 ms, once |
| `FerrisMoment::moved_house(id)` | the page "New in version" when things have moved | on his own feet, his closed chest over his head | a click on him: he lifts it once, 640 ms |
| `FerrisMoment::swept(id)` | the same page for a version with small corrections | a broom in his claw | a click on him: two strokes, 640 ms |
| `FerrisMoment::at_home(id)` | the window "About FerrisPass", on its ground | on his chest, with the key | his eyes follow the pointer; a click on him turns the key once around his claw, 720 ms |
| `FirstStar` | the star of an entry, the first time somebody makes a favorite | none: the star itself stands there before and after | that first star, by a click or by ⌘D: the starfish from his head wobbles in its place, 640 ms, once and never again |
| `Ferris::breathing(id).after(&ride)` | the lock screen | asleep, as before | a click on a lock button: he rides the lid of the chest down, sits, shuts his eyes and sleeps, 640 ms |

`evening::is_late` says when it is late, from a time the caller passes in. `EveningLine` lets the line that says he has turned in stand once per evening.

The chest and the die are controls and no figures, so they keep the times of controls:

- **The chest.** `LockButton` is 28 by 28 and called "Lock everything", "Alles sperren" in German; its tooltip adds the keys. The lid stands open while FerrisPass is unlocked and shuts under the pointer in 120 ms. `Chest` is the drawing alone, for a control that brings its own surface. `FpIcon::ChestShut` is the sign of a vault that is locked; the row says so in words as well.
- **The die.** `RollButton` shows the die and a word, and the caller passes both the word and the name for VoiceOver. A hidden password looks the same before and after it is rolled, so the new side is the only sign that it is new. The die always lands on a side that looks clearly different, 320 ms after a click: at least three dots come or go (`differ_clearly`). At 16 points one or two are easy to miss, and after a key or on a production entry nothing moves that would point them out. So a 2 never follows a 3, and a 4 never a 5. A second click throws it again at once. `Die` and `DieFace` are the parts for another control. Among the sides that are left, the new one is a random number of its own. The die never gets to see the password, so what it shows says nothing about it.

## Where he may appear, and where never

He may appear on a page that has nothing to show, and on the lock screen. There he fills a space that is empty anyway, and nobody is in the middle of something. The small lock screen that stands in the Dock for a locked window has him too, asleep as on the large one.

He never appears

- on the page of an entry of a production system. Whoever opens one has to see at once that it is production, and to read carefully;
- next to a wrong password, a save or a sync that failed, a conflict, or a deletion. Someone who may have lost something does not want to be cheered up. The same is true beside a notice that something typed into an entry is lost, and after the warning that quitting would lose it. An entry that only waits behind the lock comes back by itself, so he sleeps beside that;
- on the page about a version that closes a security hole or repairs a loss, or next to an update that failed. `Ferris` in `src/ui/vm/news.rs` decides that, and only for a head that says all is well;
- on the Security page, and next to a sentence about copying or wiping. What FerrisPass says about safety is meant seriously, and a figure next to it makes it sound less so;
- after a search without a result while a vault is locked. He has not looked everywhere then, and the picture would say he has;
- twice in a view. Two figures compete, and neither is a character any more.

The words beside him carry the whole meaning. A page has to make sense to someone who does not see him, since VoiceOver says nothing about him.

## The rules of his motions

1. **The state changes first, and the picture follows.** No click and no key waits for him. On the lock screen the vault is locked before the ride begins, and Touch ID, Return and the password field work in its first frame.
2. **Only the pointer sets him off.** The very first star is the exception. The page without favorites says to press ⌘D, so it answers the key too, once in the life of the app. `motion::figure` gives a figure its time after a pointer or a click, and none after a key, after something the person did not do, and with Reduce Motion. A figure may take up to 1200 ms (`motion::FIGURE_LIMIT`), much longer than a control, because it stands beside the work and not in its way. `motion::figure_time` refuses a longer one when the app is compiled.
3. **Whatever comes in between ends it.** A key, another window in front, a dialog and Reduce Motion show the still picture in the next frame (`motion::may_move`). Nothing goes on afterwards. A page that puts something of its own over him passes `.covered(true)`.
4. **One motion at a time.** The same trigger during a motion does nothing. The die is the exception, since every throw is a new password.
5. **At rest he costs nothing.** While the pointer rests, no frame is drawn and no timer runs. The eyes follow the pointer from its own events. A motion asks for frames of the display and stops asking at its end. One timer exists for something that begins later: the first wave in a new vault, and the eye that shuts in the evening. The breath of the lock screen is the one motion that goes on by itself, as before.
6. **He is hidden from assistive technology.** No figure has an id, a role or a name in the accessibility tree.

## The ride on the lock screen

A click on the lock button in the toolbar locks the vault, as before, and then begins the ride. `click_lock_vault` keeps the click and calls the lock service, which locks and wipes everything (see [p1a-13-lock-without-a-window.md](p1a-13-lock-without-a-window.md)). When the view hears that it is done, `on_locked` shows the lock screen and `ride_the_lid_down` begins the ride. After Command-L, an automatic lock, a lock of macOS, a press by VoiceOver and with Reduce Motion he sleeps from the first frame. The same holds when a save still runs: the screen that waits for it comes first, and nobody expects him any more when it goes.

When the ride is over he lies there with all three Z for four tenths of a second before he breathes in (`Breath::just_asleep`). A breath takes the Z away first, and the picture that says he is asleep would be gone as soon as it is there.

For this a lock leads to the lock screen of the vault that was on the screen. Until now it led to the welcome screen, and the vault had to be picked from the list again. It holds for every lock, in one place: `note_vault_on_screen` in `src/ui/legacy/shell/lock_screen.rs` remembers which vault the window is about, with every change and once more before the service locks, and `show_what_was_locked` asks for its password once nothing is open any more.

- **A second lock changes nothing but what was typed.** The Mac locks its screen a moment after someone has locked FerrisPass, or the window closes: the lock screen stays, he sleeps at once, and the password field is empty and protected by secure input again. It is the same while another vault waits for its password and the first one is still open behind it. Both are locked then, and the one that waits stays on the screen.
- **A Mac that wakes up takes nothing away.** macOS reports that seconds after the person is back. The report locks a vault that is still in memory, in case the lock before it was missed. When there is none, it is ignored, and a password that is being typed stays. So does an unlock that has just begun; one that was under way for more than 5 seconds ends, since it may be from before the Mac went to sleep. The whole rule is in the lock service.
- **The lock does not wait for the disk.** The vault can lie on a share that no longer answers. The lock does not look for a key file next to it (`ask_again_after_lock`), so the contents leave the screen with the next frame. The lock screen looks for the key file afterwards, off the main thread, and its field comes up when there is one. A password that is sent before that answer is in still finds the key file.
- **Touch ID waits** until someone clicks the button or presses Return, because a lock is no wish to unlock.
- **Behind another app** the password field may keep the caret, and secure input is off until the window is in front again.
- **Escape** leads on to the welcome screen, and a lock there does not lead back.
- **A dialog** that is open stays, and the lock screen is there when it closes.

## How the pictures are made

Each picture is a list of sprites, bottom to top, on a canvas of 1000 by 800 units. There are 37 of them under `assets/brand/ferris/`, each in one color, which is a token: `brand.ferris.*` for him and his things, `text.secondary` for the Zzz, the moth and the stick of the broom. `brand.ferris.hollow` is new, the dark inside of the chest, for a lid that is open. Lid and base of the chest are two sprites now.

- `ferris/sprites.rs` lists the sprites, says which token fills each, and paints a picture.
- `ferris/poses.rs` has one function for each scene. It takes the time since the motion began, in milliseconds, and returns the picture. It knows no window and no clock.
- `ferris/moments.rs` decides when a scene moves: the pointer, the clock, and what ends it.
- `ferris.rs` has the figure of the lock screen with its breath, the ride and the wake-up.

GPUI turns a sprite around the middle of its `viewBox`. To turn something around another point, as the lid around its hinge, `Together` in `poses.rs` moves the middle along.

## How to add a scene

1. Check the list above. If the page has something to show, it needs no figure. Write the words first: they have to work alone.
2. Draw what is missing as a sprite: one color, no color in the file, and the point it turns around in the middle of a square `viewBox`. Add it to `sprites!` with its token and the square. The tests there check that the file and the list agree.
3. Write the pose in `poses.rs` as a function of the time. At 0 and from its last millisecond on it returns the still picture. Take its time from `motion::figure_time`.
4. Add the scene to `Scene` in `moments.rs`, with its width, its time and its picture, and a constructor on `FerrisMoment` that takes only what the picture needs.
5. Add it to the lists in the tests of both files: `every_motion_begins_and_ends_with_the_still_picture` and `nothing_jumps_from_one_moment_to_the_next` in `poses.rs`, and the list of moments with a motion in `moments.rs`, which holds the rules above for each.
6. Show it on the page "Ferris" of the gallery, live and as steps, and look at it at its smallest size, light and dark, on a display with 1x as well.

## What the tests show

- `ferris/poses.rs`: every motion begins and ends with its still picture, nothing jumps between two frames, arms stay at the shoulders and things in the claw, and the ride leaves no gap between lid, wedge and base.
- `ferris/moments.rs`: the eyes follow and nothing is drawn while the pointer rests; one motion at a time; a key, the background, a dialog, something of the app over the page and Reduce Motion end each motion at its still picture; the first wave comes once for each vault and only after a click; no accessibility node.
- `ferris.rs`: the ride follows the clock, needs a click, does not begin twice, and ends for the same reasons; he lies still for a moment before his first breath.
- `chest.rs` and `die.rs`: the lid follows the pointer from wherever it is; the die lands on a side that looks clearly different, and each of those comes up about as often; both end at once for the same reasons and draw nothing at rest.
- `good_night` in `src/ui/legacy/shell/lock_screen_tests.rs` runs the real shell: the vault is gone before the first frame, Touch ID and the field work during the ride, and every other kind of lock shows him asleep. `locked_again` next to it locks an app that is locked already, by the shortcut, by macOS and by closing the window, and wakes the Mac up.

Each of these rules was taken out once, and a test failed:

| Rule taken out | Test that failed |
|---|---|
| the vault is locked before the ride begins | `the_vault_is_locked_before_ferris_rides` |
| Touch ID waits after a lock | `the_lock_screen_never_waits_for_ferris` and nine more |
| only a click begins the ride | `without_a_click_ferris_is_asleep_at_once` |
| no ride after a late save | `after_a_late_save_ferris_is_asleep` |
| a dialog that is open stays | `a_dialog_that_is_open_already_stays` |
| a key ends a motion | `everything_else_ends_a_motion_with_the_still_picture`, `everything_else_ends_the_ride` and five more |
| the background ends a motion | the same two and three more |
| a dialog ends a motion | `everything_else_ends_a_motion_with_the_still_picture`, `everything_else_ends_the_roll`, `everything_else_leaves_the_lid_open` |
| Reduce Motion ends a motion | the same three and two more |
| a figure moves only for the pointer | `a_figure_moves_only_for_the_pointer_and_within_its_limit` and two more |
| a second trigger during a motion does nothing | `one_motion_at_a_time`, `a_click_during_a_ride_does_not_begin_another` |
| the die lies still on production entries | `without_a_click_only_the_side_changes` |
| the side of the die is random | `the_side_is_a_random_number_of_its_own` |
| the new side looks clearly different | the same |
| the breath after a ride begins with its rest | `the_ride_follows_the_clock` |
| the lock screen stays after a second lock | `during_the_ride_the_lock_screen_stays`, `the_vault_that_waits_stays_on_the_screen` and four more |
| a second lock ends the ride | `during_the_ride_the_lock_screen_stays` |
| nothing is left of the visit before the lock | `the_lock_screen_begins_anew` and one more |
| the field is protected again after a lock | `what_was_typed_goes_and_the_field_stays_protected` and one more |
| and when the lock came while the window was hidden | `a_window_that_was_hidden_protects_the_field` |
| nothing is held behind another app | `behind_another_app_nothing_is_held` |
| the vault on the screen is noted before the lock | `the_vault_on_the_screen_is_noted_before_the_lock` |
| a Mac that wakes up takes nothing from a locked app | `the_mac_that_wakes_up_takes_nothing_away`, `a_wake_up_takes_nothing_from_a_user_who_is_back` |
| a Mac that wakes up locks a vault that is still open | `a_mac_that_wakes_up_locks_a_vault_that_is_still_open`, `a_mac_that_wakes_up_locks_a_vault_behind_the_lock_screen` |
| Escape does not lead back to the lock screen | `escape_leads_on_to_the_other_vaults` and five more |
| a lock does not look for the key file | `the_key_file_is_looked_for_after_the_lock` |
| the key file is found afterwards, also for a password sent early | the same |

## Limits

- The pictures were drawn without a screen and compared with the drawings they were made from. How the motions feel, and whether they are still welcome after a week, has to be found out in the app.
- When the page of a new vault comes up behind something else, the first wave is dropped and not made up for.
- The app has to pass the kind of the last input to `motion::note_input`, as the windows do at their root. Without it the first wave in a new vault never comes.
