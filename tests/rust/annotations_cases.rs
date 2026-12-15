use super::*;
fn p(x: i32, y: i32) -> POINT {
    POINT { x, y }
}

#[test]
fn handles_and_outlines_preserve_hit_order() {
    let points = [p(10, 10), p(90, 70)];
    let mut mark = Mark {
        tool: RECTANGLE,
        color: 0,
        size: 1,
        font_px: 0.0,
        points: points.as_ptr(),
        count: points.len(),
        text: Wide::owned([]),
        text_pos: p(0, 0),
        bounds: area(points[0], points[1]),
    };
    assert!(hit(&mark, &points, p(50, 9), 7));
    assert!(!hit(&mark, &points, p(50, 40), 7));
    let list = handles(mark.bounds);
    assert_eq!(
        (list[0].x, list[0].y, list[3].x, list[3].y),
        (10, 10, 90, 40)
    );
    mark.tool = ELLIPSE;
    assert!(hit(&mark, &points, p(88, 40), 7));
    assert!(!hit(&mark, &points, p(50, 40), 7));
    mark.tool = MOSAIC;
    assert!(hit(&mark, &points, p(50, 40), 7));
    mark.tool = PEN;
    assert!(hit(&mark, &points, p(50, 40), 7));
}

#[test]
fn resize_edges_can_cross_and_shift_constraints_keep_shape() {
    let a = p(10, 20);
    let b = p(90, 80);
    let selection = area(a, b);
    assert_eq!(qk_selection_edges(selection, p(9, 19), 7), 5);
    assert_eq!(qk_selection_edges(selection, p(40, 40), 7), 0);
    let limits = area(p(0, 0), p(300, 300));
    let new = qk_resize_mark(RECTANGLE, a, b, 0, p(110, 100), limits);
    assert_eq!((new.a.x, new.a.y, new.b.x, new.b.y), (90, 80, 110, 100));
    let snapped = qk_constrain_shape(RECTANGLE, a, p(35, 30));
    assert_eq!((snapped.x, snapped.y), (35, 45));
    let img = qk_pin_image_point(p(-4, 43), 2.0, 10, 12);
    assert_eq!((img.x, img.y), (0, 11));
}

#[test]
fn editing_a_mark_uses_the_original_geometry_for_each_mouse_event() {
    for tool in [RECTANGLE, ELLIPSE, ARROW, PEN, MOSAIC] {
        let mut store = MarkStore(Vec::new(), None, None);
        let p = |x, y| POINT { x, y };
        let base = p(30, 25);
        let limit = RECT {
            left: 0,
            top: 0,
            right: 500,
            bottom: 500,
        };
        qk_mark_store_begin(&mut store, tool, 0, 1, base);
        unsafe {
            qk_mark_store_step(&mut store, p(90, 100), &limit, false);
        }
        assert!(qk_mark_store_commit(&mut store) != 0);
        qk_mark_edit_begin(&mut store, 0, base, -1);
        assert!(!qk_mark_edit_move(&mut store, p(32, 27), limit, 3));
        assert!(qk_mark_edit_move(&mut store, p(38, 43), limit, 3));
        assert_eq!((store.0[0].points[0].x, store.0[0].points[0].y), (38, 43));
        assert!(qk_mark_edit_move(&mut store, p(53, 52), limit, 3));
        assert_eq!((store.0[0].points[0].x, store.0[0].points[0].y), (53, 52));
        assert!(qk_mark_edit_end(&mut store));
        assert!(!qk_mark_edit_active(&store));
    }
}

#[test]
fn hit_mark_takes_precedence_over_starting_another_annotation() {
    let mut store = MarkStore(Vec::new(), None, None);
    let p = |x, y| POINT { x, y };
    let area = RECT {
        left: 0,
        top: 0,
        right: 500,
        bottom: 500,
    };
    let _ = qk_mark_store_begin(&mut store, MOSAIC, 0, 0, p(30, 30));
    unsafe {
        qk_mark_store_step(&mut store, p(90, 90), &area, false);
    }
    assert_eq!(qk_mark_store_commit(&mut store), 2);
    for tool in [0, TEXT, PEN] {
        let hit = qk_mark_store_press(&mut store, p(45, 60), -1, -1, tool, 0, 0, 5, true);
        assert_eq!(hit.action, MarkPressAction::EditMark);
        assert_eq!(hit.index, 0);
        let handle = qk_mark_store_press(&mut store, p(30, 30), 0, 0, tool, 0, 0, 5, false);
        assert_eq!(handle.action, MarkPressAction::MoveHandle);
    }
}
