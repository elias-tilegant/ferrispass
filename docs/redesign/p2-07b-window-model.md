# P2.07b: The main window's model

The main window has a model: everything it shows and decides, as code that runs without a window. It is in `src/ui/vm/main/`, reads the vault through `src/app/state/read.rs` and has its texts in `locales/main.yml`.

Started from `rebuild` at `898cbf6` on 2026-12-23.

## What it is

`MainWindowVm` keeps a place, a search, a chosen kind and a selection of its own. A view tells it what somebody did (`go_to`, `set_query`, `show_kind`, `pick`, `step`, `press`, `reveal`), calls `refresh`, and draws three things:

| Part | Type | Holds |
|---|---|---|
| Sidebar | `SidebarVm` | flat rows in three zones: places, customers or folders, vaults, trash; the sync state for the foot |
| List | `ListVm` | the head with name, count and kinds; the heads of the groups and the rows, with their heights |
| Page | `Page` | an entry, nothing selected, a new vault, no favorites, an empty place, or a search without a match |

| File | What it decides |
|---|---|
| `app/state/read.rs` | What a window reads of the open vault. No function in it changes the state |
| `index.rs` | One pass over the vault: kinds, order, folders, the way into the network |
| `landscape.rs` | Which SAP systems belong together, as a pure function |
| `rows.rs`, `sidebar.rs`, `detail.rs`, `pages.rs` | The list, the places, the page of an entry, the pages without one |
| `the_match.rs` | Which place a match is in, and where the window is when the search is over |
| `apart.rs` | ["Security" and "When someone leaves"](security-page.md): two lists that are no place of the vault |
| `rules.rs`, `clock.rs` | When a key has to wait, the order of Esc, what ends by itself |
| `names.rs`, `words.rs` | Cleaning other people's text; words for kinds and roles |

## The order of the list

Inside a folder the way into the network comes first, then the system lines by name, each from development to production, then systems without a line, websites, servers, passwords, notes and the rest, each by title. Entries without a title come last in their kind. "All entries" stands by folder of the first level, in the order of the sidebar, and in that order inside each. What is in no folder has no row in the sidebar and comes last, under "Not in a folder". A folder with folders in it is grouped by those, any other place by kind. One kind alone needs no head. Numbers in a name count as numbers, as in Finder: "Harbor Street 2" stands before "Harbor Street 10". Every list asks `ByName` in `src/domain/by_name.rs` for that.

A search has no groups and no order of its own. It lists what `rank` finds, in that order. `read.rs` lends the entries and copies none, protected values included. `a_search_lists_in_the_order_of_the_ranking` and `a_search_lists_what_was_found_in_the_order_of_the_ranking` hold the order.

The second line of a row names the folders wherever nothing above the row does, from the customer or the folder of the first level down: "Nordhafen AG, SAP". Two customers can both have an NHP 100, and each can have it in a folder "SAP". Under a head the row names only the folders below that head. The line is left out where a folder says it: a system of the line EWM in a folder "EWM" does not say it again. The user and the client always stand there, also when the folder is called the same, since the entry would look like one without them. A folder "Kunden" is left out of the name, since every customer is in it. The page, the name VoiceOver reads, the head of the list and the question before a production system always have all of them. A folder without a name that can be shown is an "Untitled folder" everywhere, and a vault whose file has such a name is an "Untitled vault". Whether a name can be read is decided in one place for every window and for the editor, `can_be_read` in `src/domain/unseen.rs`, and `src/ui/vm/readable.rs` says what is shown of it: spaces, control characters, marks for the writing direction and characters that are drawn as nothing, such as U+200B, are no name. An entry with such a title is "Untitled", and a user name like that is left out.

After the folder, the line or the program come the client and the user. The client stands there when the title does not have its number: three entries "SAP ERP PRD" for the clients 000, 100 and 200 would otherwise look the same.

The groups of a folder go by kind and line, not by the words of their heads. Somebody can call a line "SAP systems".

"Recently used" does not move the row somebody copies from. It puts itself in order once nothing is selected and when somebody opens it again.

With nothing selected the page offers the last six entries used since the vault was unlocked. While there are none, it offers up to three favorites.

A kind that was chosen never makes a place or a search look empty. While there is nothing of that kind the list shows all of them, and the choice in the head says so.

### The place of a match

A search goes through the whole vault, except the trash, whatever place was shown. Until it is over no row of the sidebar is the shown place. `mark_of` says which one has the selected match: its folder, or the nearest folder around it that has a row, or "All entries" for an entry in no folder. Nothing unfolds for that. Without a match no place is marked. "Security" and "Differences" are no places of the vault and keep the mark they have.

When the search is cleared, a match somebody picked stays selected. If the place from before does not list it, the window goes to the row of its place, found as for the mark. If it does, the place stays. A match that was only the first one is dropped, and everything is as it was before the search.

| The search began in | With a picked match it ends |
|---|---|
| "All entries" | there, since it lists every match |
| a folder | there, if the match is in it or in a folder inside it |
| "Favorites", "Recently used", a tag, "With a code" | there, if the match is one of them |
| the trash | in the folder of the match, which is never in the trash |
| "Security", "Differences" | there |

A kind or a tag chosen for the place ends when the search begins, and one chosen for the matches ends with it. Whether the place lists the match does not depend on them. The next search begins at the place where the last one ended.

### Kinds

`app::kinds` knows SAP systems, remote access and web logins, and calls everything else a web login. The model divides the rest by what an entry has:

| Kind | Has | Says |
|---|---|---|
| Server | an `rdp://`, `ssh://` or `vnc://` address | "Server" |
| Website | an address a browser opens | "Login" |
| Password | a password, and none of the above | "Password" |
| Note | a note and nothing else | "Note" |
| Other | none of these: a customer number, a passport number in a field, a one-time code alone | nothing |

Cisco and Citrix make a lot besides ways into a network, and `app::kinds` calls every entry that names one of them a remote access. With the address of a website, and without the word VPN or AnyConnect in the title, the address or a tag, it is a website here: "Cisco Webex", "Citrix ShareFile". What somebody wrote down in `REMOTE_CLIENT` always holds. Quick access still says "Remote access" for the two.

The kind, the role of a system and whether it is production come from every field, protected ones included. Every text comes from what the page may show. Where a field is protected and the title says a system, a client or a program instead, the title counts only while it says the same as the field.

A Wi-Fi password is therefore a "Password" and not a "Login". The last one is told by what is not there, which is no certain sign, so neither the row nor the page names a kind for it. The second line of a row never names the kind: the tile shows it. A row with nothing else to say has no second line. Each kind has one key in `locales/glossary.yml`, so its word changes in one place for the whole app. The rule belongs into `app::kinds`, so that quick access says the same; it stands in `ListKind::of` until then.

SAP systems are still recognised by a title of the form "SID client" alone. In a private vault "BMW 320" has that form and is shown as an SAP system. That too is for `app::kinds` to settle, for every window at once.

### Customers and folders

The standard word is "Folders". When somebody called a folder of the first level "Customers" or "Kunden", the folders in it stand under a head of their own, in front of the others, and are groups of their own in the list. The head says what that folder is called, so it is the person's word and not one of ours. It is never guessed from what the entries hold. `holds_customers` in `index.rs` is the one place that decides it, and the place to read a mark on a single folder once the vault has one.

Websites stand under "Logins" in every vault. An SAP system, a VPN or a video call beside them does not change the word.

A vault without SAP says no word about it. `a_private_vault_says_no_word_about_sap` goes through a household's vault in both languages.

## Systems that belong together

Two rules put systems into a line, and both hold inside one folder only:

1. The systems name the same line in `SAP_LINE`, in any case.
2. Without a line of their own: the same client, and system ids equal in the first two characters.

A system without `SAP_LINE` joins a named line when the second rule leads to exactly one. A role nobody has is a gap. "Missing" is a claim about the customer, so it is made only when the role of every system in the line is known and no other system of the customer may be the one. That search is wide where the two rules are strict: it goes through all folders of the customer or the first level, and the first two characters of the system id or the name of the line are enough, whatever the client says. With such a system around, the line leaves the role out. Several users of one system, or several clients in it, are no line when there is nothing else beside them. Two entries for one system in a line are told apart by the title, then the user, then the folder. The function takes five roles; `SAP_ROLE` knows four, so nothing is a pre-production system yet.

## The page of an entry

The main action goes by the kind: sign in to an SAP system, open a website, copy the password of everything else. A button that cannot act stays and says why: the names of the fields that are missing, that SAP GUI is not installed, or the field with an `&`, an `=` or a line break in it, which the launch file cannot carry. No model has the password, so whether the file can carry that turns out at the launch. The button names a client only when the launch file will hold it.

The question before a production system says whose it is: "Nordhafen AG, SAP, NHP, client 100". The vault stands in front of that when the system is in no folder, and when FerrisPass knows more than one vault: somebody can keep one for each customer.

A vault has one name, in the sidebar, under a search, on the page, in the question and on the lock screen: `lock::shown_name`. When another vault FerrisPass knows has the same one, the folder stands next to it, "Work in Clients". Large and small letters make no difference there.

"Connect first" needs exactly one way into the network in the folder of the system or, when that has none, in the folder above. Two candidates mean no line. Only SAP systems and servers have it. The way in is an entry with `REMOTE_CLIENT`; without one, a remote access with the word VPN in its title. The name of a program alone is not enough. What lies loose in the vault itself or in a folder "Kunden" lies beside everything else there. It has no first step and is none, neither for its neighbors nor for the folders below.

An SAP system whose `SAP_USER` differs from the user of the entry has both, "SAP user" and "User". Each field has the id its value is read by, so a copy gives what the line shows.

There is room for one notice, the worst first: a failed save, a password that has expired, one that expires within 14 days. The failed save says what every window says about it (`ui::vm::save`): what stands in the way, where the changes are, and what helps. "Save again" is there where the same save can ever work. The notice stays while FerrisPass tries again by itself, so that the button under it does not jump with every try.

## What the keys mean

An entry is selected because somebody picked it, because a search put it first, or because the one that was selected is gone. Who deletes or restores an entry goes on with the one next to it, and the next press means that one, as in a list of mail. When the entry went away by itself, by a sync, nobody has seen that coming: the view lets a press do nothing that began before, or in the first 300 ms after. An entry that only moved is still the same entry and stays picked.

The first match of a search behaves like any other entry, also when it is a production system. Return always does something there: it asks, as everywhere, and the next one signs in.

When a search has nothing left next to the entry that is gone, because it was the last one of the chosen kind, its first match is selected, like a neighbor.

A click on the main button picks the entry.

Before the first sign-in to a production system since the vault was unlocked the page asks, once for each system. The question and the list of what was confirmed are the ones of quick access (`src/ui/vm/question.rs`, `src/app/confirmed.rs`): a yes there counts here and the other way round, and closes the question that still stands in the other window. It belongs to what the sign-in goes to and not to the entry. A second press is the answer only when the question has been on the screen for 300 ms, so that neither a Return that was on its way nor a slow frame answers it. A key that is held down repeats for longer than that, and the model cannot tell a repeat from a press. The view can, and lets no repeat through. The model cannot see the screen, so the view says when it has drawn the question (`question_drawn`). Without that call no press signs in to a production system.

The question is about the entry as it was when the button was pressed. Any change of the vault takes it back, also one by a sync, and so do another selection, any change of what is searched for, also when the same system comes first again, and SAP GUI that turns out to be missing. The next press asks again.

An `EntryKey` names the vault it is from for as long as that is unlocked, besides the id. A copy of a vault has the same ids, and a key left over from the one matches nothing in the other.

A secret is shown for 60 seconds by the button and 6 by the key; the key never cuts short what the button started. It ends with another selection, a new search, a lock and when the view says so (`hide_secret`: another app in front, a dialog). An entry can be taken back for 8 seconds, and only while it is in the trash. Several that went there in a row come back one after another, the last one first, and each deletion and each one that comes back starts the 8 seconds anew. Times are passed in, so the view owns the one timer, and `revealed` and `undoable` compare the time themselves: a late timer shows nothing for longer.

## No secret

No type of the model can hold a password, a one-time code or the value of a protected extra field. The page says that there is one; the view reads it by the entry's key while it draws.

An address is shown as its host, with a port when it has one, and with its scheme unless it is a website. A user, a password or a token can stand in every other part. When nobody can tell for certain which part is the host, the page says that there is an address and hides it. A password with a `/`, `?` or `#` that nobody escaped does that, and so do an address of a database, a command, and an `@` behind the host. The one exception is an `@` right after a slash, as in `https://video.example/@nora`: it names a profile, and the host is shown as long as the host has a dot and neither a login nor a port.

A field somebody added can hold a secret although the vault does not mark it as protected. It is hidden when

- it is called a password, a PIN, a key, a token or a seed, by the names KeePassXC, KeePass, KeeOtp, KeeTrayTOTP, 1Password and Bitwarden give the seed of a one-time code among them. Short words count only as whole ones: "Shipping" has no PIN in it, and a "Key User" is a person. What comes after the name makes no difference: "API Key (Prod)" and "api_key_prod" are keys;
- its value is a token by itself: it begins like those of GitHub, GitLab, Stripe, OpenAI, Anthropic, Slack or Google, it is a JWT, a UUID, a long number in hex or in Base64, or it follows `Bearer` or `Basic`. A name in one piece that has letters and digits in it, `win2019dc01ffm02`, changes less often between them than a token of that length, and stays readable. So does what is written like a host, with or without a port, whatever its parts look like;
- its value is or holds a seed: `otpauth:`, Google Authenticator's export, `steam://`, or Base32 in one piece or in the groups it is shown in;
- its value holds a login (`nora:...@host`, `scott/...@db`), names a secret and says it (`password=...`, `Password: ...`), or is a command or a SAProuter string with a password;
- an address in it carries, behind the host, something called token, key, sig, code, session or password, or a long value from a machine. `?a=1`, `?lang=de` and the words of a title in a path do not hide it.

The same holds for the fields of an SAP system and a remote access the page reads, `SAP_HOST` and `REMOTE_CLIENT` among them: hidden, they give no fact, no name and no line. Nobody asked for such a field to be hidden, so it stays in reach. It has a line that says it is there, the eye shows it, and a copy takes it, as for a password.

These are guesses from known forms, and no list of them is complete. Whoever wants a field to be hidden for certain marks it as protected. The forms stand in one table in `tests/secrets.rs`, which goes through every field that is read; a new form belongs there first.

A vault can store title, user, address and notes as protected too. They are shown all the same, as in quick access: they are what the window is for.

`no_text_of_the_model_is_a_secret` puts a marked value into 33 places, takes the window through everything it can show, in both languages, and looks for the marks in every text of the model. The walk takes each type apart field by field, so a new field does not compile until somebody decides on it. `debug_names_no_secret_and_nobodys_data` does the same for `Debug`, which also leaves out titles, users, addresses and notes.

The model does hold names, users, addresses and notes in memory. `refresh` drops them all once no vault is open; a view that keeps a clone of `ListVm::items` or `SidebarVm::rows` has to let go of it then.

### Earlier versions

`VaultDocument::versions` lists the earlier versions of an entry, newest first and without a value. The place in the list decides, as everywhere, and not the time: the last one is what the last change replaced. [architecture.md](../architecture.md#order-of-the-earlier-versions) says why.

`version_secret` reads a value of one, for a button. `AppState::version_secret` wants the state of the vault the list was read in and answers nothing once the vault has changed: an edit puts a new version on top, and the same number would be another password. The list, the page of one version and the way to bring it back are in [earlier-versions.md](earlier-versions.md).

## Built once per change

The vault is read once for each of its states, and the sidebar, the list and the page once for each change of what they show. `refresh` compares and says which of the three are new. `a_call_without_a_change_builds_nothing_with_5000_entries` and `a_change_builds_what_it_touches_once_and_nothing_else` count it. Which row has the match is kept beside the rows, so another match builds none of the sidebar.

Measured on 2026-12-23 in a release build (`measure_building_for_1000_and_5000_entries`, the middle of 51 runs in milliseconds; the longest run of all was 14.1 ms). The Mac was busy with other work.

| What changed | 1,000 entries | 5,000 entries |
|---|---|---|
| Nothing | under 0.001 | under 0.001 |
| Another entry is selected | 0.02 | 0.02 |
| Another place | 0.02 | 0.06 |
| Another search | 1.1 | 5.2 |
| The vault, so everything is built anew | 1.0 | 5.8 |

To measure again: `cargo test --release --lib measure_building -- --ignored --nocapture`.

## What it leaves to the view

- Sizes, colors, glyphs, cutting to a width, and what is animated.
- The value of a secret, the one-time code and its ring, and how long a copy lasts. They change by the second and would build the list with them. `copy_shown` says where a running copy is mentioned.
- What happened after a press: "Handed to SAP GUI", "Typed in".
- The editor. `esc` knows it, the model does not.
- Focus, and when to call `hide_secret`, `end` and `refresh`. A press wants a `refresh` before it as well, so that a change of the vault counts.
- To call `question_drawn` each time it draws a page with a question.

## What has no source yet

None of these has a row, a zero or a guess in its place. Their words are in `locales/main.yml` and on the list of reserved keys.

| Missing | Until then |
|---|---|
| A mark that a folder is a customer | the folder's name decides |
| Which entries a sync brought or changed: the history has titles, no ids | no "new", no "changed", no "3 new since" |
| Whether a vault is one's own or a team's | the vault stands with its name alone |
| Whether SAP GUI is installed: nothing looks for it | `SapGui::Unknown`, and the button acts |
| Typing into programs | `Surroundings::typing` is false, and a remote access copies its password |
| A search through several vaults | the search names the one vault it goes through, and "no match" names the others as not searched |
| Pre-production as a role in `SAP_ROLE` | the line has room for it |
| Why a sync failed, as a reason: the status is a sentence | "Not synced", never "Offline" |

## Tests that fail when a rule is taken out

Each rule was taken out once on 2026-12-23, and at least one test failed each time. More than 100 were tried; these are the ones that matter most.

| Taken out | Fails |
|---|---|
| A protected field shows its value | `no_text_of_the_model_is_a_secret`, `a_protected_field_and_a_seed_say_only_that_they_are_there` |
| The index reads the whole entry instead of what may be shown | `no_text_of_the_model_is_a_secret` |
| An address keeps its login | `no_text_of_the_model_is_a_secret`, `an_address_shows_its_host_and_nothing_else` |
| A form of a password, a token or a seed is not known: each rule in turn | `no_form_of_a_password_or_a_seed_is_shown_in_any_field` |
| A short word for a secret counts inside of another word, or every query counts | `a_field_without_a_secret_keeps_its_text` |
| The fields of an SAP system are read whatever they hold | `no_form_of_a_password_or_a_seed_is_shown_in_any_field` |
| What is hidden out of caution cannot be reached any more | `what_is_hidden_out_of_caution_is_as_easy_to_use_as_a_password` |
| `Debug` prints a title | `debug_names_no_secret_and_nobodys_data`, `debug_of_a_button_names_no_system_and_no_program` |
| An entry that a sync put there counts as picked | `a_deleted_entry_gives_way_to_its_neighbor` |
| A production system a search put first signs in without a question | `return_after_a_search_asks_in_production` |
| The question stays while somebody types on | `typing_on_closes_the_question` |
| Production is not asked about | `the_first_sign_in_to_a_production_system_is_asked_about` |
| The time of the question counts from the press and not from when it was drawn | `a_question_nobody_saw_takes_no_answer` |
| The question stays after a change of the vault, of the selection or of SAP GUI | `a_change_takes_the_question_back` |
| A view may forget `question_drawn` | `a_view_that_never_says_what_it_drew_is_stopped` |
| The question names no vault | `the_question_names_the_vault_where_no_folder_tells_whose_it_is` |
| The kind and production come from the shown fields only | `protected_fields_say_what_an_entry_is_and_nothing_else` |
| A title counts although a protected field says something else | `a_title_that_a_protected_field_contradicts_is_not_repeated_as_a_fact` |
| Systems of two folders mix | `two_customers_with_the_same_systems_never_mix` |
| An outdated list still hands out an earlier password | `an_earlier_password_is_read_only_from_the_list_it_was_pointed_at_in` |
| A late timer shows a secret for longer | `a_secret_is_shown_for_60_seconds_by_the_button_and_6_by_the_key` |
| The list is built on every call | `a_call_without_a_change_builds_nothing_with_5000_entries` |
| A search is sorted like a place | `a_search_lists_what_was_found_in_the_order_of_the_ranking` |
| Notes are cut like names | `a_note_is_cleaned_and_never_cut` |
| Only the innermost folder is named | `two_customers_are_told_apart_when_their_systems_lie_deeper` |
| The question leaves out whose system it is | `the_first_sign_in_to_a_production_system_is_asked_about`, `the_plain_question_names_the_customer_too` |
| A gap is claimed although another folder may hold the system | `no_gap_is_claimed_for_a_system_the_customer_may_have` |
| Any remote access counts as the way in | `only_a_vpn_that_is_told_for_certain_is_a_first_step` |
| A VPN in no folder counts as the way in | `a_vpn_in_no_folder_is_nobodys_first_step`, `what_lies_loose_beside_a_vpn_is_not_behind_it` |
| The name of Cisco or Citrix makes a remote access of a website | `a_website_is_a_login_beside_a_vpn_and_for_a_video_call` |
| A row leaves out a client the title does not say | `systems_that_differ_only_by_client_are_told_apart` |
| The head of the list names the innermost folder only | `the_head_of_a_folder_says_whose_it_is` |
| Two vaults of one name look the same somewhere | `a_vault_has_the_same_name_wherever_it_is_said` |
| The selection is lost with the last match of a kind | `a_chosen_kind_never_makes_a_place_or_a_search_look_empty` |
| `SAP_USER` is shown under the id of the user | `a_copy_gives_what_the_line_shows` |
| An address is parsed although its login has no certain end | `an_address_without_a_certain_host_is_not_shown_at_all`, `no_text_of_the_model_is_a_secret` |
| Another vault with the same ids counts as the same | `another_copy_of_the_same_vault_starts_anew`, `a_key_of_another_vault_matches_nothing` |
| An entry deleted during a search is selected after it | `an_entry_deleted_during_a_search_does_not_come_back_with_its_end` |
| The sidebar marks the place from before the search | `the_sidebar_marks_the_place_of_the_selected_match` |
| A match in a folded folder has no mark | `a_match_in_a_folded_folder_is_marked_at_the_one_around_it` |
| A picked match ends beside a list without it | `a_cleared_search_ends_where_the_picked_match_is` |
| An entry with nothing but a user is a password | `an_entry_says_no_kind_it_does_not_have` |
| Earlier versions are listed the oldest first | `earlier_versions_are_listed_newest_first_and_without_their_values` |
