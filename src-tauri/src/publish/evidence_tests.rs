use super::*;

const CLICK: i64 = 1_700_000_000;

fn card(text: &str, at: i64) -> Card {
    Card { id: at.to_string(), handle: "Me".into(), at: Some(at), text: text.into(), labelled: false }
}

fn page(cards: Vec<Card>) -> Snapshot {
    Snapshot { page: "ok".into(), path: "/me".into(), me: Some("me".into()), cards, toast_text: None, toast_post_id: None }
}

fn view(cards: Vec<Card>, text: &str) -> View {
    page(cards).view(text, CLICK, "111")
}

#[test]
fn a_text_is_found_the_way_x_shows_it() {
    let sent = "Big day \u{1F680} for us, see https://example.com/launch and tell me what you don\u{2019}t like @naval";
    let shown = "Big day for us, see example.com/launch and tell me what you don't like @naval";
    assert!(matches!(view(vec![card(shown, CLICK + 5)], sent), View::Found(_)));
    let long = "word by word this is a very long post that X cuts off after some lines and then shows a link to read more of it";
    assert!(matches!(view(vec![card(&format!("{}\u{2026}", &long[..80]), CLICK + 5)], long), View::Found(_)));
}

#[test]
fn another_post_with_the_same_start_is_not_taken_for_the_text() {
    let a = "Good morning everyone, here is the number of today for the launch: one";
    let b = "Good morning everyone, here is the number of today for the launch: two";
    assert_eq!(view(vec![card(b, CLICK + 5), card("old words", CLICK - 90_000)], a), View::Similar, "so the app asks and does not post");
}

#[test]
fn the_search_ends_only_after_many_older_posts_in_a_row() {
    let old = |n: i64| card("something old", CLICK - 5_000 - n);
    let ends = |cards: Vec<Card>| {
        let mut timeline = Timeline::default();
        timeline.observe(&page(cards), since(CLICK));
        timeline.is_past_the_click()
    };
    assert!(!ends(vec![]), "an empty page proves nothing");
    assert!(!ends(vec![old(1)]), "an old post can stand above a new answer");
    assert!(!ends(vec![old(1), old(2), old(3), old(4), card("new", CLICK), old(5)]));
    assert!(ends(vec![card("new", CLICK), old(1), old(2), old(3), old(4), old(5)]));
    assert!(!ends((1..9).map(|n| Card { labelled: true, ..old(n) }).collect()), "pinned posts and reposts say nothing");
    assert!(!ends((1..9).map(|n| Card { handle: "other".into(), ..old(n) }).collect()));
    let stranger = Card { handle: "other".into(), ..card("hello world", CLICK + 5) };
    assert_eq!(view(vec![stranger], "hello world"), View::Nothing);
}

#[test]
fn a_wrong_clock_or_a_text_without_words_never_counts_as_absent() {
    assert_eq!(view(vec![card("hello world", CLICK - 3_600)], "hello world"), View::Similar);
    assert_eq!(view(vec![card("old", CLICK - 5_000)], "\u{1F680}\u{1F680}"), View::Similar);
}

#[test]
fn a_number_emoji_that_x_shows_as_a_picture_is_not_a_word() {
    assert!(matches!(view(vec![card("one plan two steps", CLICK + 5)], "1\u{FE0F}\u{20E3} one plan 2\u{FE0F}\u{20E3} two steps"), View::Found(_)));
}

#[test]
fn only_the_success_message_or_a_post_link_is_proof() {
    let submission = crate::publish::attempts::Submission { draft_id: "d".into(), kind: TextKind::Quote, target_handle: "a".into(), target_post_id: "111".into(), text: "hello world".into() };
    let attempt = Attempt { id: "a".into(), submission, clicked_at: CLICK };
    let says = |text: &str| Snapshot { toast_text: Some(text.into()), ..page(vec![]) }.proof_of(&attempt);
    assert_eq!(says("Your post was sent\nView"), Some(Sighting::Found { url: None }));
    for text in ["Added to your Bookmarks", "Whoops! You already said that.", "Something went wrong", "Your post could not be sent", "Your reply wasn\u{2019}t sent"] {
        assert_eq!(says(text), None, "{text}");
    }
    let link = |id: &str| Snapshot { toast_post_id: Some(id.into()), ..page(vec![]) }.proof_of(&attempt);
    assert_eq!(link("222"), Some(Sighting::Found { url: Some("https://x.com/me/status/222".into()) }));
    assert_eq!(link("111"), None, "a link to the original post is not a link to the quote");
}
