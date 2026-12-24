# P2.10: Parts of the page "Security"

What the pages "Security" and "When someone leaves" need besides the parts of the main window. [security-page.md](security-page.md) says what the pages find out and what they may say; this is only about how it is drawn.

The parts live in `src/ui/ds/components/security/`. They take values, words and handlers and know no vault. The pages are places of the main window, so lists, titles, fields, tiles, the main action and the quiet verbs are the ones it has.

| Part | For | Not for |
|---|---|---|
| `Advice` | What is wrong with an entry and what to do: a headline with a sign, the reason, up to a few numbered steps and the main action | One sentence with one verb. That is `Notice` of the main window |
| `AdviceStep` | A step of it, with its number and its quiet verbs | |
| `PageHead` | The title of a page without an entry, and one sentence | An entry, which has `EntryTitle` |
| `First` | The one entry to begin with and the button that opens it | A list of suggestions |
| `Tally`, `Tallies` | How many of each kind there are, small | A score. Kinds without an entry are left out |
| `MarkedRow` | A row with a number, a check mark or a sign before it: a check, a locked vault, a step of the other page | |
| `ThinBar` | How far a step is that takes many days | A task the app is doing right now |
| `SideNote` | What is never checked | |
| `ListEnd` | A row behind the last entry of a list: what is hidden, or the way to another page | Something the arrow keys go to |
| `DayField`, `DayRow` | A day out of a calendar, and the row it stands in | A time, or a range of days |

## Rules

- Everything hangs on the axis of an entry. Titles begin on it, and numbers, signs and labels stand before it, so nothing moves sideways when a page takes the place of another.
- One button of a page is copper. Every verb beside a step is quiet and has no key.
- A check mark stands only for what is done. A notice that waits for the file (`AdviceTone::Underway`) has no sign at all.
- A bar that has begun shows at least a dot, and one that is not done never looks full.
- In a narrow entry the verbs go under their sentence, and an explanation under the name it explains. In the narrowest one the labels stand over their values, and numbers and signs stay beside their words.
- Nothing moves or counts by itself. There is no Ferris on these pages.

## The calendar

A button with the day in it opens a sheet of six weeks, so that it has one size in every month. The names of the months and days, the day a week begins on and the way a date is written come from the region of the Mac, like every date in the app. The calendar is always the Gregorian one: a Mac set to another one would show other numbers here than the vault has.

| Key | |
|---|---|
| ← → | the day before, the day after |
| ↑ ↓ | the same weekday a week earlier or later |
| Page Up, Page Down | the same day a month earlier or later, or the last day of a shorter month |
| Home, End | the first and the last day of the week |
| Return, Space | choose the day and close |
| Escape | close and change nothing |
| Tab | round through the days, "Remove the day" and the two arrows; not out of the calendar |

The keys belong to the calendar while it is open. The window around it, where Return and the arrows mean the list, hears none of them. A key that is held down closes it or picks a day once; the rest of that press goes nowhere. A press outside closes the calendar, and so does one on its own field. It also closes when the keyboard goes elsewhere, and does not take it back. While the window is in the background it stays.

Only the day with the mark can have the focus. A press on another day that ends beside it leaves the keyboard where it was. When the day is removed from outside while the focus is on "Remove the day", the focus goes to the days.

The calendar goes from the year 1000 to 9999. The first and the last month leave the places of other years empty, and no day there can be picked. The day that is chosen already is no change. "Remove the day" is there only while there is one.

`DayField` keeps the focus, the month that is open and its texts. macOS makes a formatter for the text of every day, 43 of them for a month, so the texts stay until the month, the language or the region is another one. The day comes from outside with every frame, and `DayPicked` says what somebody chose. `DayField::forget` empties the field for a lock.

## What VoiceOver hears

The words of a row are one stop: the title, and the sentence under it. A step says its place first, "Step 2 of 4, done". `ThinBar` is a progress indicator whose name says the numbers. A day of the calendar has its whole date as its name, with "today" where it is, and says that it is the chosen one. A new month is read out whenever the focus is not on a day, whether an arrow or a key turned the page. On a day the focus goes along, and VoiceOver reads the day. `Advice` reads its headline out only when it came up by itself, such as "New password saved" (`Advice::news`).

## What was added to other parts

- `EntryRow::done` ends the first line of a row with a check mark, behind the role of the system.
- `Voice::Leads` puts a verb beside the second line of the list's head: "115 old, 42 new" and "Back". VoiceOver does not read it out by itself.
- `QuietVerb::leaves` draws the arrow out of a box behind words that open another app.
- `SelectField::unset` shows what to do in the quieter color while nothing is chosen.
- `src/i18n/calendar.rs` has the week, the names of days and months, and whole dates.
- The text of a date (`fmt::day_and_year`) uses the Gregorian calendar whatever the Mac is set to.

## How it is tested

The tests draw the parts in a window without a screen. They check every word VoiceOver gets, where the words stand at eight widths and two text sizes, the limits of the bar, and each key of the calendar inside a window that has a binding of its own for the same key. The steps of the calendar are also tried on random days.

The design gallery has the parts on the page "Security", put together as the pages are, in the three shapes of an entry.

## How to check this on a Mac

1. In the design gallery, open "Security" and go through a calendar with VoiceOver: the arrows read whole dates, and a new month is read out.
2. Set the region to the United States: the week begins with Sunday and the field reads "November 30, 2026". With Germany it begins with Monday.
3. Set the calendar in System Settings to the Buddhist one: the year stays 2026.
