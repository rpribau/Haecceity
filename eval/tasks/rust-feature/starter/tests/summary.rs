use summary::{stats, summarize, Summary};

#[test]
fn median_values() {
    assert_eq!(stats::median(&[]), None);
    assert_eq!(stats::median(&[5.0]), Some(5.0));
    assert_eq!(stats::median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(stats::median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
}

#[test]
fn summary_has_median() {
    let xs = [9.0, 1.0, 5.0];
    assert_eq!(
        summarize(&xs),
        Summary { count: 3, mean: Some(5.0), median: Some(5.0) }
    );
    assert_eq!(xs, [9.0, 1.0, 5.0]);
    assert_eq!(summarize(&[]).median, None);
}
