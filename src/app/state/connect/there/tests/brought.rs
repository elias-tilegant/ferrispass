//! How many entries the vault here has got from the file it was tied to.

use super::*;

/// One is new there, one was changed there, one is new here and one was changed
/// here. On top of that come those somebody has to decide about.
#[gpui::test]
fn it_counts_what_the_vault_has_got(cx: &mut TestAppContext) {
    at_home!("it_counts_what_the_vault_has_got");
    use Side::{Local, Remote};
    let answered: [(&[Side], usize); 4] = [
        (&[], 2),
        (&[Local], 2),
        (&[Remote], 3),
        (&[Remote, Local, Remote], 4),
    ];
    for provider in BOTH {
        for (answers, came) in answered {
            let old = vault_with(5);
            let (mut mine, mut theirs) = (old.clone(), old);
            add(&mut mine, "Mine");
            add(&mut theirs, "Theirs");
            change(&mut mine, "Entry 00", "newer here", 5);
            change(&mut theirs, "Entry 01", "newer there", 5);
            for number in 0..answers.len() {
                let title = format!("Entry {:02}", number + 2);
                change(&mut mine, &title, "from here", 5);
                change(&mut theirs, &title, "from there", 60);
            }
            let app = bench(provider, &mine, &theirs, HERE, cx);
            let same = app.finds_the_same(cx);
            let number = app.tie(same, cx);
            cx.run_until_parked();
            assert_eq!(app.open_questions(cx), answers.len());
            for side in answers {
                app.answers(*side, cx);
            }
            cx.run_until_parked();
            assert_eq!(app.first_sync(cx), FirstSync::Worked);
            assert_eq!(app.brought(number, cx), came, "{answers:?}");
            config::delete(&app.vault()).unwrap();
        }
    }
}
