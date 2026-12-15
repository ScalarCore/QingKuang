use super::*;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn native_snapshot_hit_order_uses_top_window_and_smallest_controls() {
    let desktop = rect(-500, 0, 700, 600);
    let entries = [
        Entry {
            hwnd: ptr::null_mut(),
            rect: rect(-200, 20, 200, 450),
            children: vec![rect(-160, 40, 180, 390), rect(-140, 80, -70, 135)],
        },
        Entry {
            hwnd: ptr::null_mut(),
            rect: rect(-300, 10, 300, 500),
            children: vec![rect(-130, 100, -115, 120)],
        },
    ];
    let result = sync_chain(&entries, desktop, POINT { x: -120, y: 110 });
    assert_eq!(result.len(), 3);
    assert_eq!(result[0].left, -140);
    assert_eq!(result[1].left, -160);
    assert_eq!(result[2].left, -200);
    assert!(sync_chain(&entries, desktop, POINT { x: 700, y: 300 }).is_empty());
}

#[test]
fn clipping_and_near_duplicate_filter_hold_across_virtual_screen_origins() {
    for x in [-2048, -301, 0, 501] {
        let clip = rect(x, 10, x + 200, 180);
        let mut chain = Vec::new();
        add(&mut chain, rect(x - 12, 5, x + 120, 100), clip);
        add(&mut chain, rect(x + 1, 12, x + 121, 98), clip);
        add(&mut chain, rect(x + 210, 20, x + 250, 52), clip);
        add(&mut chain, rect(x + 50, 70, x + 54, 100), clip);
        assert_eq!(chain.len(), 1);
        assert_eq!((chain[0].left, chain[0].top), (x, 10));
        assert!(!contains(clip, POINT { x: x + 200, y: 50 }));
    }
}

#[test]
fn replacing_and_cancelling_requests_invalidate_old_generations() {
    let bounds = rect(0, 0, 200, 200);
    let detector = Detector {
        windows: vec![Entry {
            hwnd: ptr::null_mut(),
            rect: bounds,
            children: vec![],
        }],
        bounds,
        work: Arc::new(Work::default()),
        worker: Some(thread::spawn(|| {})),
    };
    let first = detector.request(POINT { x: 20, y: 20 }, ptr::null_mut());
    let second = detector.request(POINT { x: 25, y: 20 }, ptr::null_mut());
    assert!(second > first);
    assert_eq!(next_request(&detector.work).unwrap().generation, second);
    detector.stop();
    assert_ne!(detector.work.generation.load(Ordering::Relaxed), second);
    assert!(detector.work.state.lock().unwrap().request.is_none());
}
