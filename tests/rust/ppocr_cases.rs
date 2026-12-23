use super::*;

#[test]
fn sampler_keeps_bgr_order_and_zero_padding() {
    let pixels = [0xff112233, 0xff445566, 0xff778899, 0xffaabbcc];
    let image = Image {
        pixels: &pixels,
        w: 2,
        h: 2,
    };
    let actual = image.sample(
        [0.0, 0.0, 2.0, 2.0],
        (&Curve::default(), 0.0),
        2,
        2,
        3,
        [0.0; 3],
        [1.0; 3],
    );
    for (channel, expected) in [
        [0x33, 0x66, 0x99, 0xcc],
        [0x22, 0x55, 0x88, 0xbb],
        [0x11, 0x44, 0x77, 0xaa],
    ]
    .into_iter()
    .enumerate()
    {
        let values = &actual[channel * 6..channel * 6 + 6];
        assert_eq!(values[2], 0.0);
        assert_eq!(values[5], 0.0);
        for (&value, expected) in [values[0], values[1], values[3], values[4]]
            .iter()
            .zip(expected)
        {
            assert_eq!(value, expected as f32 / 255.0);
        }
    }
    let actual = image.sample(
        [0.0, 0.0, 2.0, 2.0],
        (&Curve::default(), 0.0),
        1,
        1,
        1,
        [0.0; 3],
        [1.0; 3],
    );
    assert_eq!(actual, [127.5 / 255.0, 110.5 / 255.0, 93.5 / 255.0]);
}

#[test]
fn ctc_collapses_repetitions_and_keeps_runs_separated_by_blanks() {
    let prob = [
        0.1, 0.7, 0.2, 0.1, 0.8, 0.1, 1.0, 0.0, 0.0, 0.1, 0.7, 0.2, 0.1, 0.45, 0.45, 0.1, 0.1, 0.8,
    ];
    let runs = ctc(&prob, 3);
    let states: Vec<_> = runs
        .iter()
        .map(|r| (r.class, r.first, r.last, r.prob))
        .collect();
    assert_eq!(states, [(1, 0, 1, 0.8), (1, 3, 4, 0.7), (2, 5, 5, 0.8)]);
}
