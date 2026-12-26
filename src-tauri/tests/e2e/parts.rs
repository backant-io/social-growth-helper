use crate::desk::Desk;
use crate::{data, faults, read, send};
use std::future::Future;
use std::pin::Pin;

pub struct Part {
    pub name: &'static str,
    pub run: fn(Desk) -> Pin<Box<dyn Future<Output = ()>>>,
}

macro_rules! parts {
    ($($file:ident::$name:ident),* $(,)?) => {
        &[$(Part { name: stringify!($name), run: |d| Box::pin($file::$name(d)) }),*]
    };
}

pub const PARTS: &[Part] = parts![
    faults::no_confirmation,
    faults::link_comes_later,
    read::analytics,
    send::buttons,
    send::live_action_check,
    data::move_to_a_new_computer,
    data::wipe_closes_each_chrome,
    send::discard_while_replies_wait,
    send::follow,
    send::reply_from_scout,
    send::quote_in_german,
    send::thread_continues_after_a_failed_part,
    send::thread,
    send::post_with_media,
    send::direct_message,
    read::replies_under_own_post,
    read::scout_search,
    read::scout_following_in_german,
    read::mentions,
    read::mentions_in_the_background,
    read::scout_watched_profiles,
    faults::changed_selectors,
    faults::slow_page,
    faults::bad_answers_of_x,
    faults::bad_service_worker,
    faults::copy_shows_each_click,
    faults::options_of_cargo_test,
    faults::only_the_copy_answers,
];

pub const NOT_BUILT_YET: &[&str] = &[];
