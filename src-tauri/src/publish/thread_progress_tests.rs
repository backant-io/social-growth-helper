use super::*;
use crate::creator::commands::{creator_stop_thread, creator_thread_progress};
use crate::publish::needs_answer;
use crate::publish::thread::{PartState, ThreadProgress, PROGRESS_EVENT};
use tauri::Listener;

impl App {
    fn stop(&self) -> Result<ThreadProgress, AppError> {
        creator_stop_thread(self.app.handle().clone(), self.app.state(), self.app.state(), self.ids[1].clone())
    }

    fn progress(&self) -> Vec<ThreadProgress> {
        creator_thread_progress(self.app.state(), self.app.state()).unwrap()
    }

    fn listen(&self) -> Arc<Mutex<Vec<Value>>> {
        let told = Arc::new(Mutex::new(vec![]));
        let pages = told.clone();
        self.app.listen(PROGRESS_EVENT, move |event| {
            let progress: Value = serde_json::from_str(event.payload()).unwrap();
            let states: Vec<Value> = progress["parts"].as_array().unwrap().iter().map(|part| part["state"].clone()).collect();
            let mut pages = pages.lock().unwrap();
            if pages.last() != Some(&json!(states)) {
                pages.push(json!(states));
            }
        });
        told
    }
}

fn states(progress: &ThreadProgress) -> Vec<PartState> {
    progress.parts.iter().map(|part| part.state.clone()).collect()
}

fn on_x_as(id: &str) -> PartState {
    PartState::OnX { url: Some(format!("https://x.com/me/status/{id}")) }
}

#[tokio::test]
async fn the_open_pages_learn_the_state_of_each_part_while_the_thread_goes_out() {
    let a = app(&PARTS);
    let told = a.listen();
    a.working(a.publish(&PARTS)).await.unwrap();
    let on_x = |id: &str| json!({ "kind": "on_x", "url": format!("https://x.com/me/status/{id}") });
    let (waits, goes_out) = (json!({ "kind": "waits" }), json!({ "kind": "goes_out" }));
    assert_eq!(
        *told.lock().unwrap(),
        [
            json!([waits, waits, waits]),
            json!([goes_out, waits, waits]),
            json!([on_x("700"), waits, waits]),
            json!([on_x("700"), goes_out, waits]),
            json!([on_x("700"), on_x("701"), waits]),
            json!([on_x("700"), on_x("701"), goes_out]),
            json!([on_x("700"), on_x("701"), on_x("702")]),
        ]
    );
    assert_eq!(a.progress(), [], "no thread goes out now");
    assert!(a.stop().unwrap_err().to_string().contains("does not go out now"));
}

#[tokio::test]
async fn the_progress_shows_a_part_that_failed_and_a_part_that_is_not_confirmed() {
    let a = app(&PARTS);
    let told = a.listen();
    a.page.0.lock().unwrap().hides_links = true;
    a.working(async {
        a.publish(&PARTS).await.unwrap();
        let last = told.lock().unwrap().last().cloned().unwrap();
        assert_eq!((&last[0], &last[1]["kind"], &last[2]), (&json!({ "kind": "on_x", "url": null }), &json!("failed"), &json!({ "kind": "not_sent" })));
        assert!(last[1]["reason"].as_str().unwrap().contains("X does not show its link yet"), "{last}");
    })
    .await;

    let a = app(&PARTS);
    let told = a.listen();
    a.page.0.lock().unwrap().refuses = Some("First");
    a.working(a.publish(&PARTS)).await.unwrap();
    let last = told.lock().unwrap().last().cloned().unwrap();
    assert_eq!((&last[1], &last[2]), (&json!({ "kind": "not_confirmed" }), &json!({ "kind": "not_sent" })));
}

#[tokio::test]
async fn in_the_time_between_two_parts_the_user_sees_the_progress_posts_a_different_text_and_stops_the_rest() {
    let a = app(&PARTS);
    let st = a.app.state::<AppState>();
    set_thread_gap(&st.db.lock().unwrap(), 3600);
    let p3 = a.app.state::<Phase3>();
    let other = own_post(&st.db.lock().unwrap(), &st.profile_id, "A different post");
    let user = async {
        a.first_part_is_on_x(&p3).await;
        assert_eq!(a.progress().iter().map(states).collect::<Vec<_>>(), [vec![on_x_as("700"), PartState::Waits, PartState::Waits]]);
        assert!(a.publish(&PARTS).await.unwrap_err().to_string().contains("already goes out"), "a second click starts nothing");
        let posted = creator_publish(a.app.state(), a.app.state(), other.clone(), "A different post".into(), vec![], None).await.unwrap();
        assert_eq!(posted.status, "published");
        a.stop().unwrap()
    };
    a.working(async {
        let (shown, stopped) = tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(a.publish(&PARTS), user) }).await.unwrap();
        assert_eq!(states(&stopped), [on_x_as("700"), PartState::NotSent, PartState::NotSent]);
        assert_eq!(statuses(&shown.unwrap()), ["published", "draft", "draft"]);
        assert_eq!(a.on_x(), [(PARTS[0].to_string(), None), ("A different post".to_string(), None)]);
        assert_eq!(a.queued(), PARTS[1..], "the parts stay in the queue");
        assert!(needs_answer::list(&st.db.lock().unwrap(), &st.profile_id).unwrap().is_empty());

        set_thread_gap(&st.db.lock().unwrap(), 0);
        assert_eq!(statuses(&a.publish(&PARTS).await.unwrap()), ["published"; 3], "the thread can go on");
    })
    .await;
    let answers: Vec<_> = a.on_x().into_iter().map(|(_, answers)| answers).collect();
    assert_eq!(answers, [None, None, Some("700".to_string()), Some("702".to_string())]);
}

#[tokio::test]
async fn a_stop_while_a_part_goes_out_keeps_only_the_later_parts_back() {
    let a = app(&PARTS);
    let (handle, id) = (a.app.handle().clone(), a.ids[2].clone());
    let stopped = Arc::new(Mutex::new(None));
    let answer = stopped.clone();
    let stop = move || *answer.lock().unwrap() = Some(creator_stop_thread(handle.clone(), handle.state(), handle.state(), id).unwrap());
    a.page.0.lock().unwrap().while_it_types = Some((PARTS[1], Box::new(stop)));
    let shown = a.working(a.publish(&PARTS)).await.unwrap();
    assert_eq!(states(stopped.lock().unwrap().as_ref().unwrap()), [on_x_as("700"), PartState::GoesOut, PartState::NotSent]);
    assert_eq!(statuses(&shown), ["published", "published", "draft"]);
    assert_eq!(a.on_x(), chain(&PARTS[..2]));
}

#[tokio::test]
async fn a_stop_ends_the_thread_at_once_while_a_different_post_goes_out() {
    for (sent, gap) in [(0, 0), (1, 0), (1, 3600)] {
        let a = app(&PARTS);
        let (st, p3) = (a.app.state::<AppState>(), a.app.state::<Phase3>());
        let told = a.listen();
        set_thread_gap(&st.db.lock().unwrap(), gap);
        a.working(async {
            let mut different_post = p3.wait_for_publish_turn().await;
            let user = async {
                while a.on_x().len() < sent {
                    drop(different_post);
                    tokio::task::yield_now().await;
                    different_post = p3.wait_for_publish_turn().await;
                }
                while a.progress().is_empty() {
                    tokio::task::yield_now().await;
                }
                (a.stop().unwrap(), different_post)
            };
            let (shown, (stopped, different_post)) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(a.publish(&PARTS), user) }).await.expect("the thread ends with the stop");
            assert_eq!(statuses(&shown.unwrap()).iter().filter(|s| **s == "published").count(), sent);
            assert_eq!(told.lock().unwrap()[0], json!([{ "kind": "waits" }, { "kind": "waits" }, { "kind": "waits" }]), "the pages show the thread also before its first part has its turn");
            assert_eq!(states(&stopped).iter().filter(|s| **s == PartState::NotSent).count(), PARTS.len() - sent);
            assert_eq!(a.progress(), []);
            assert_eq!(a.queued(), PARTS[sent..], "the parts stay in the queue");
            drop(different_post);
            assert!(!p3.try_search_turn().unwrap().is_wanted_by_a_click(), "no click waits now");

            set_thread_gap(&st.db.lock().unwrap(), 0);
            assert_eq!(statuses(&a.publish(&PARTS).await.unwrap()), ["published"; 3], "the thread can go on");
        })
        .await;
        assert_eq!(a.on_x(), chain(&PARTS));
    }
}
