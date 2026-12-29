use super::*;

const PASSWORD: &str = "ofen kurve lachs fahne tal";

fn typed(text: &str) -> Recall {
    let mut recall = Recall::default();
    recall.type_text(text);
    recall
}

fn words(recall: &Recall) -> Vec<&str> {
    (0..WORDS).map(|n| recall.word(n)).collect()
}

#[test]
fn a_space_goes_on_and_after_the_fifth_word_it_checks() {
    let mut recall = Recall::default();
    for key in "ofen  kurve lachs fahne tal".chars() {
        assert_eq!(recall.type_text(&key.to_string()), Typed::Here);
    }
    assert_eq!(words(&recall), ["ofen", "kurve", "lachs", "fahne", "tal"]);
    assert_eq!(recall.at(), 4);
    assert_eq!(recall.type_text(" "), Typed::Check);
    assert!(recall.check_words(PASSWORD));

    // An empty field keeps the cursor, also the last one.
    let mut recall = typed("ofen kurve lachs fahne ");
    assert_eq!(recall.type_text(" "), Typed::Here);
    assert_eq!(recall.at(), 4);
    assert!(!recall.is_complete());
}

#[test]
fn backspace_goes_back_to_the_word_before() {
    let mut recall = typed("ofen kur");
    for _ in 0..3 {
        recall.backspace();
    }
    assert_eq!((recall.at(), recall.word(1)), (1, ""));
    recall.backspace();
    assert_eq!((recall.at(), recall.word(0)), (0, "ofen"));
    recall.backspace();
    assert_eq!(recall.word(0), "ofe");
    recall.clear_word();
    recall.backspace();
    assert_eq!((recall.at(), recall.word(0)), (0, ""));
}

#[test]
fn a_wrong_word_is_named_and_the_button_waits_for_a_change() {
    let mut recall = typed("ofen kurve lauch fahne tal");
    assert!(recall.is_complete());
    assert!(!recall.check_words(PASSWORD));
    assert_eq!(recall.wrong(), [2]);
    assert_eq!(recall.at(), 2, "the cursor is where something is to do");
    assert_eq!(recall.mark(0), Mark::Right);
    assert!(!recall.is_complete());

    recall.backspace();
    assert_eq!(recall.wrong(), [] as [usize; 0]);
    assert_eq!(recall.mark(4), Mark::Right, "the others keep their tick");
    recall.clear_word();
    assert!(!recall.is_complete());
    recall.type_text("lachs");
    assert!(recall.check_words(PASSWORD));

    // Moving the cursor changes nothing.
    let mut recall = typed("ofen kurve lauch fahne tal");
    recall.check_words(PASSWORD);
    recall.go_to(0);
    assert!(!recall.is_complete());
}

#[test]
fn the_words_have_to_be_typed_as_they_unlock_the_vault() {
    let mut recall = typed("Ofen kurve lachs fahne ta");
    assert!(!recall.check_words(PASSWORD));
    assert_eq!(recall.wrong(), [0, 4]);
}

#[test]
fn an_own_password_is_compared_as_a_whole() {
    let own = "Regen tuba, blechdach  sieben";
    let mut recall = Recall::default();
    assert!(!recall.check_own(own), "nothing was typed");
    recall.type_own("Regen tuba, blechdach sieben");
    assert!(!recall.check_own(own));
    assert!(recall.own_was_wrong());
    assert!(!recall.is_complete());
    // The page empties its field, which is no change by the person.
    recall.type_own("");
    assert!(recall.own_was_wrong());
    recall.type_own("R");
    assert!(!recall.own_was_wrong());
    recall.type_own(own);
    assert!(recall.check_own(own));
}

#[test]
fn a_field_has_an_end() {
    let mut recall = typed(&"ä".repeat(500));
    assert_eq!(recall.word(0).chars().count(), LONGEST_WORD / 2);
    assert_eq!(recall.words[0].capacity(), LONGEST_WORD);
    recall.type_text("\u{7}\u{1b}");
    assert_eq!(recall.word(0).chars().count(), LONGEST_WORD / 2);
}

#[test]
fn what_was_typed_is_not_in_the_debug_text() {
    let mut recall = typed("ofen kurve");
    recall.type_own("ofen");
    assert_eq!(format!("{recall:?}"), "Recall(..)");
}
