//! What somebody does while something else is on its way.

use super::*;

/// The last answer is in the vault, and the write has to wait for a save that runs
/// already. There is nothing to cancel any more.
#[gpui::test]
fn nobody_cancels_what_the_vault_has_taken(cx: &mut TestAppContext) {
    at_home!("nobody_cancels_what_the_vault_has_taken");
    for provider in BOTH {
        let old = vault_with(2);
        let (mut mine, mut theirs) = (old.clone(), old);
        change(&mut mine, "Entry 00", "from here", 5);
        change(&mut theirs, "Entry 00", "from there", 60);
        add(&mut theirs, "Theirs");
        let app = bench(provider, &mine, &theirs, HERE, cx);
        let same = app.finds_the_same(cx);
        let number = app.tie(same, cx);
        cx.run_until_parked();
        assert_eq!(app.open_questions(cx), 1);
        assert_eq!(app.does(number, cx), PutTogether::Compares);

        app.state.update(cx, |state, cx| state.save_async(cx));
        app.answers(Side::Remote, cx);
        assert_eq!(app.does(number, cx), PutTogether::SavesHere);
        app.state
            .update(cx, |state, cx| state.cancel_the_copy(number, cx));
        assert!(app.settings().is_some());
        assert!(app.is_tied(number, cx));
        cx.run_until_parked();
        assert_eq!(app.first_sync(cx), FirstSync::Worked);
        assert_eq!(app.brought(number, cx), 2);
        let what = |db: &Database| (titles(db), password_of(db, "Entry 00"));
        let both = app.here(what);
        assert_eq!((both.0.len(), both.1.as_deref()), (3, Some("from there")));
        assert!(app.there(HERE, what) == both);
        config::delete(&app.vault()).unwrap();
    }
}
