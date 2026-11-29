//! Tests for `App`, `Entity<T>`, `WeakEntity<T>`, single-borrow lease guard,
//! `cx.defer(...)`, `cx.notify()`, `cx.observe()`, `cx.emit()`, and `cx.subscribe()`.

use std::cell::RefCell;
use std::rc::Rc;

use jian_ui::{App, Context, Entity, UiError};

struct Counter {
    count: i32,
    log: Rc<RefCell<Vec<String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CountChanged {
    new_value: i32,
}

#[test]
fn entity_update_read_and_weak_lifecycle() {
    let mut app = App::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let counter = app.new_entity({
        let log = Rc::clone(&log);
        move |_cx| Counter { count: 10, log }
    });
    let weak = counter.downgrade();

    assert_eq!(counter.read(&app).count, 10);
    assert_eq!(app.entity_count(), 1);

    counter.update(&mut app, |c, cx| {
        c.count += 5;
        cx.notify();
    });
    assert_eq!(counter.read(&app).count, 15);
    assert!(weak.upgrade().is_some());

    drop(counter);
    assert!(weak.upgrade().is_none());
    assert_eq!(app.entity_count(), 0);
    assert!(matches!(
        weak.update(&mut app, |c, _| c.count),
        Err(UiError::EntityNotFound { .. })
    ));
}

#[test]
#[should_panic(expected = "reentrant borrow of Entity")]
fn reentrant_update_of_same_entity_panics_explicitly() {
    let mut app = App::new();
    let entity = app.new_entity(|_| Counter {
        count: 0,
        log: Rc::new(RefCell::new(Vec::new())),
    });
    let same = entity.clone();

    entity.update(&mut app, |c, cx| {
        c.count = 1;
        // Violates the GPUI single-borrow lease invariant: must panic explicitly!
        cx.update_entity(&same, |inner, _| {
            inner.count = 2;
        });
    });
}

#[test]
fn try_update_returns_structured_reentrant_error() {
    let mut app = App::new();
    let entity = app.new_entity(|_| Counter {
        count: 0,
        log: Rc::new(RefCell::new(Vec::new())),
    });
    let same = entity.clone();

    entity.update(&mut app, |c, cx| {
        c.count = 1;
        let err = same.try_update(cx.app_mut(), |inner, _| {
            inner.count = 2;
        });
        assert!(matches!(err, Err(UiError::ReentrantEntityBorrow { .. })));
    });
    // Lease must remain cleanly restored after the checked error.
    assert_eq!(entity.read(&app).count, 1);
}

#[test]
fn cx_defer_executes_in_order_after_lease_unwinds() {
    let mut app = App::new();
    let log = Rc::new(RefCell::new(Vec::new()));
    let entity = app.new_entity({
        let log = Rc::clone(&log);
        move |_| Counter { count: 0, log }
    });

    entity.update(&mut app, |c, cx| {
        c.log.borrow_mut().push("sync-1".to_string());
        c.count = 1;

        cx.defer(|c, cx| {
            c.log
                .borrow_mut()
                .push(format!("defer-1(count={})", c.count));
            c.count += 10;
            cx.defer(|c, _| {
                c.log
                    .borrow_mut()
                    .push(format!("defer-nested(count={})", c.count));
                c.count += 100;
            });
        });

        cx.defer(|c, _| {
            c.log
                .borrow_mut()
                .push(format!("defer-2(count={})", c.count));
            c.count += 1;
        });

        c.log.borrow_mut().push("sync-2".to_string());
    });

    assert_eq!(entity.read(&app).count, 112);
    assert_eq!(
        *log.borrow(),
        vec![
            "sync-1",
            "sync-2",
            "defer-1(count=1)",
            "defer-2(count=11)",
            "defer-nested(count=12)",
        ]
    );
}

#[test]
fn observe_and_subscribe_deliver_notifications_and_typed_events() {
    let mut app = App::new();
    let log = Rc::new(RefCell::new(Vec::new()));

    let source: Entity<Counter> = app.new_entity({
        let log = Rc::clone(&log);
        move |_| Counter { count: 0, log }
    });

    struct Watcher {
        observed_values: Vec<i32>,
        emitted_values: Vec<i32>,
    }

    let watcher = app.new_entity(|cx: &mut Context<Watcher>| {
        cx.observe(&source, |this, src, cx| {
            let val = cx.read_entity(&src).count;
            this.observed_values.push(val);
        })
        .detach();

        cx.subscribe(&source, |this, _src, ev: &CountChanged, _cx| {
            this.emitted_values.push(ev.new_value);
        })
        .detach();

        Watcher {
            observed_values: Vec::new(),
            emitted_values: Vec::new(),
        }
    });

    // Drop-cancelled subscription must NOT fire.
    let cancelled_hits = Rc::new(RefCell::new(0usize));
    let _temp_watcher = app.new_entity({
        let source = source.clone();
        let cancelled_hits = Rc::clone(&cancelled_hits);
        move |cx: &mut Context<()>| {
            let _sub_dropped_immediately = cx.observe(&source, move |_, _, _| {
                *cancelled_hits.borrow_mut() += 1;
            });
        }
    });

    source.update(&mut app, |c, cx| {
        c.count = 42;
        cx.notify();
        cx.emit(CountChanged { new_value: 42 });
    });

    assert_eq!(watcher.read(&app).observed_values, vec![42]);
    assert_eq!(watcher.read(&app).emitted_values, vec![42]);
    assert_eq!(*cancelled_hits.borrow(), 0);
}
