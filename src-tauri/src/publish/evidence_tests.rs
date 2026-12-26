use super::*;
use crate::drafts::attempts::Submission;

const CLICK: i64 = 1_700_000_000;

fn attempt(kind: TextKind, text: &str) -> Attempt {
    let (handle, post_id) = if kind == TextKind::Post { ("", "") } else { ("naval", "111") };
    let submission = Submission { draft_id: "d".into(), kind, target_handle: handle.into(), target_post_id: post_id.into(), text: text.into() };
    Attempt { id: "a".into(), submission, account: Some("me".into()), text_known: true, clicked_at: CLICK, url: None }
}

fn card(id: &str, handle: &str, text: &str, at: i64) -> Card {
    Card { id: id.into(), handle: handle.into(), at: Some(at), text: text.into() }
}

fn seen(path: &str, cards: Vec<Card>, attempt: &Attempt) -> bool {
    Snapshot { path: path.into(), cards, ..Default::default() }.proof_of(attempt).is_some()
}

#[test]
fn only_exactly_the_same_text_is_proof() {
    let shows = |sent: &str, shown: &str| seen("/Me", vec![card("7", "Me", shown, CLICK)], &attempt(TextKind::Post, sent));
    assert!(shows("Cafe\u{301}  is\nopen", "Café is open"));
    for (sent, shown) in [("We shipped v3.0", "We shipped v2.9"), ("+10%", "-10%"), ("Hello", "hello"), ("\u{2139}\u{FE0F} News", "News"), ("a long text", "a long\u{2026}")] {
        assert!(!shows(sent, shown), "{sent} / {shown}");
    }
    assert!(shows(
        "Weights didn't change. Your harness did. Pin an eval suite.",
        "Weights didn't change. Your harness did.\u{2026}"
    ));
}

#[test]
fn a_post_before_the_click_or_by_another_account_is_no_proof() {
    let post = attempt(TextKind::Post, "hello");
    assert!(seen("/me", vec![card("7", "me", "hello", CLICK)], &post));
    assert!(!seen("/me", vec![card("7", "me", "hello", CLICK - 1)], &post));
    assert!(!seen("/me", vec![card("7", "other", "hello", CLICK)], &post));
    assert!(!seen("/me", vec![Card { at: None, ..card("7", "me", "hello", CLICK) }], &post));
    assert!(!seen("/me", vec![card("7", "me", "hello", CLICK)], &Attempt { account: None, ..post }));
}

#[test]
fn a_reply_counts_only_below_the_right_post_and_a_quote_only_on_the_profile() {
    let target = || card("111", "naval", "a post", CLICK - 100);
    let mine = || card("7", "me", "hello", CLICK + 1);
    let reply = attempt(TextKind::Reply, "hello");
    assert!(seen("/naval/status/111", vec![target(), mine()], &reply));
    assert!(!seen("/naval/status/111", vec![mine(), target()], &reply), "this is higher in the conversation");
    assert!(!seen("/naval/status/222", vec![target(), mine()], &reply));
    assert!(!seen("/me", vec![mine()], &reply));
    let quote = attempt(TextKind::Quote, "hello");
    assert!(seen("/me", vec![mine()], &quote));
    assert!(!seen("/naval/status/111", vec![target(), mine()], &quote));
}

#[test]
fn a_reply_with_the_exact_text_under_the_post_is_proof_even_when_the_clock_or_account_is_missing() {
    let target = || card("111", "naval", "a post", CLICK - 100);
    let reply = attempt(TextKind::Reply, "hello");
    assert!(seen("/naval/status/111", vec![target(), card("7", "me", "hello", CLICK - 5)], &reply));
    assert!(seen("/naval/status/111", vec![target(), Card { at: None, ..card("7", "me", "hello", CLICK) }], &reply));
    assert!(seen("/naval/status/111", vec![target(), card("7", "me", "hello", CLICK + 1)], &Attempt { account: None, ..reply.clone() }));
    assert!(!seen("/naval/status/111", vec![target(), card("7", "other", "hello", CLICK + 1)], &reply));
    assert!(!seen("/naval/status/111", vec![target(), card("7", "me", "hello there", CLICK + 1)], &reply));
}

#[test]
fn a_reply_gets_a_link_only_when_the_page_or_the_attempt_names_the_account() {
    let url = |account: Option<&str>, me: Option<&str>, author: &str| {
        let cards = vec![card("111", "naval", "a post", CLICK - 100), card("7", author, "hello", CLICK + 1)];
        let page = Snapshot { path: "/naval/status/111".into(), me: me.map(str::to_string), cards, ..Default::default() };
        page.proof_of(&Attempt { account: account.map(str::to_string), ..attempt(TextKind::Reply, "hello") }).map(|p| p.url)
    };
    let mine = Some(Some("https://x.com/me/status/7".to_string()));
    assert_eq!(url(Some("me"), None, "me"), mine);
    assert_eq!(url(None, Some("me"), "me"), mine);
    assert_eq!(url(None, Some("me"), "stranger"), None);
    assert_eq!(url(None, None, "stranger"), Some(None), "it can be the reply of a stranger, so there is no link");
}

#[test]
fn a_truncated_reply_card_under_the_target_is_proof() {
    let reply = attempt(TextKind::Reply, "Weights didn't change. Your harness did. Pin an eval suite.");
    let cards = vec![card("111", "naval", "a post", CLICK - 100), card("7", "me", "Weights didn't change. Your harness did.…", CLICK + 1)];
    assert!(seen("/naval/status/111", cards, &reply));
}

#[test]
fn the_message_of_x_is_proof_only_when_it_says_sent_or_links_the_own_post() {
    let quote = attempt(TextKind::Quote, "hello");
    let says = |text: &str| Snapshot { toast_text: Some(text.into()), ..Default::default() }.proof_of(&quote);
    assert_eq!(says("Your post was sent.\nView"), Some(Proof { url: None }));
    for text in ["Added to your Bookmarks", "Whoops! You already said that.", "Something went wrong", "Your post could not be sent", "Your reply wasn\u{2019}t sent", "Your message was sent"] {
        assert_eq!(says(text), None, "{text}");
    }
    let link = |href: &str| Snapshot { toast_link: Some(href.into()), ..Default::default() }.proof_of(&quote);
    assert_eq!(link("/me/status/222"), Some(Proof { url: Some("https://x.com/me/status/222".into()) }));
    assert_eq!(link("/naval/status/222"), None);
    assert_eq!(link("/me/status/111"), None, "this is the original post");
}

#[test]
fn a_post_with_links_is_known_by_the_text_that_x_shows() {
    let shows = |sent: &str, shown: &str| seen("/me", vec![card("7", "me", shown, CLICK)], &attempt(TextKind::Post, sent));
    let long = "Read https://www.example.com/blog/a-very-long-title-for-a-post now";
    assert!(shows(long, "Read example.com/blog/a-very-lo\u{2026} now"));
    assert!(shows(long, "Read https://www.example.com/blog/a-very-long-title-for-a-post now"));
    assert!(shows("Look https://example.com/a", "Look example.com/a"));
    assert!(shows("My answer https://x.com/naval/status/111", "My answer"), "X shows the link of a post as a quote card");
    assert!(!shows("Look https://example.com/a", "Look example.com/b"));
    assert!(!shows("Look https://example.com/a", "Look"), "the link must be there");
    assert!(!shows("My answer https://x.com/naval/status/111", "My other answer"));
    assert!(!shows("Look https://example.com/a today", "Look example.com/a"));
}

#[test]
fn a_long_link_is_known_with_punctuation_and_without_a_scheme() {
    let shows = |sent: &str, shown: &str| seen("/me", vec![card("7", "me", shown, CLICK)], &attempt(TextKind::Post, sent));
    let link = "https://www.example.com/blog/a-very-long-title-for-a-post";
    for (sent, shown) in [
        (format!("Read {link}."), "Read example.com/blog/a-very-lo\u{2026}."),
        (format!("Read {link}."), "Read https://www.example.com/blog/a-very-long-title-for-a-post\u{2026}."),
        (format!("Read this ({link}), then answer"), "Read this (example.com/blog/a-very-lo\u{2026}), then answer"),
        ("Read example.com/blog/a-very-long-title-for-a-post now".into(), "Read example.com/blog/a-very-lo\u{2026} now"),
        ("Read example.com/blog/a-very-long-title-for-a-post now".into(), "Read http://example.com/blog/a-very-long-title-for-a-post\u{2026} now"),
        (format!("Wait\u{2026} read {link}"), "Wait\u{2026} read example.com/blog/a-very-lo\u{2026}"),
        ("Read https://example.com/".into(), "Read example.com"),
        ("Wait for it\u{2026}".into(), "Wait for it\u{2026}"),
    ] {
        assert!(shows(&sent, shown), "{sent} / {shown}");
    }
    for (sent, shown) in [
        (format!("Read {link}."), "Read example.com/blog/a-very-lo\u{2026}!"),
        (format!("Read {link}."), "Read example.com/blog/another-t\u{2026}."),
        (format!("Read {link}"), "Read example.com/blog"),
        ("We shipped v3.0.1 today".into(), "We shipped v3.0\u{2026} today"),
        ("Wait for it".into(), "Wait for it\u{2026}"),
    ] {
        assert!(!shows(&sent, shown), "{sent} / {shown}");
    }
}

#[test]
fn an_emoji_is_the_same_with_and_without_its_style_mark() {
    let shows = |sent: &str, shown: &str| seen("/me", vec![card("7", "me", shown, CLICK)], &attempt(TextKind::Post, sent));
    assert!(shows("I \u{2764}\u{FE0F} Rust", "I \u{2764} Rust"));
    assert!(!shows("Shipping today \u{1F680}", "Shipping today"));
    assert!(!shows("Shipping today \u{1F680}", "Shipping today \u{1F389}"));
}

#[test]
fn the_same_words_that_go_out_again_later_are_no_proof_for_the_first_post() {
    let url = |path: &str, cards: Vec<Card>, a: &Attempt| Snapshot { path: path.into(), cards, ..Default::default() }.proof_of(a).and_then(|p| p.url);
    let days = 86_400;
    let post = attempt(TextKind::Post, "Good morning");
    let feed = vec![card("900", "me", "Good morning", CLICK + 3 * days), card("501", "me", "Good morning", CLICK + 600), card("500", "me", "Good morning", CLICK + 2)];
    assert_eq!(url("/me", feed, &post).as_deref(), Some("https://x.com/me/status/500"));
    assert_eq!(url("/me", vec![card("900", "me", "Good morning", CLICK + 3 * days)], &post), None);

    let reply = attempt(TextKind::Reply, "Thanks!");
    let below = |answered: Card| vec![answered, card("7", "me", "Thanks!", CLICK + 60)];
    assert_eq!(url("/me/with_replies", below(card("222", "bob", "a different post", CLICK - 100)), &reply), None, "this reply is for a different person");
    assert_eq!(url("/me/with_replies", below(card("111", "naval", "a post", CLICK - 100)), &reply).as_deref(), Some("https://x.com/me/status/7"));
    assert_eq!(url("/naval/status/111", vec![card("111", "naval", "a post", CLICK - 100), card("7", "me", "Thanks!", CLICK + 2 * days)], &reply), None);
}

#[test]
fn a_reply_of_an_earlier_day_with_the_same_words_is_no_proof_for_the_repeat() {
    let reply = attempt(TextKind::Reply, "hello");
    let cards = vec![card("111", "naval", "a post", CLICK - 200_000), card("7", "me", "hello", CLICK - 90_000)];
    assert!(!seen("/naval/status/111", cards, &reply));
}
