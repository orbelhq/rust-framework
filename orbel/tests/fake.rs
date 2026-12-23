//! The values that the seeds write.

use orbel::Fake;

#[test]
fn gives_the_same_values_each_time() {
    let values = |mut fake: Fake| [fake.name(), fake.email(), fake.sentence(4), fake.date(), fake.word().to_owned()];

    assert_eq!(values(Fake::default()), values(Fake::default()));
}

/// A project that seeds its database again finds the same rows.
#[test]
fn never_changes_its_values() {
    let mut fake = Fake::default();
    let numbers = [fake.number(1, 9999), fake.number(1, 9999), fake.number(-5, 5)];
    let truths = [(); 6].map(|()| fake.boolean());

    assert_eq!((numbers, truths, fake.word()), ([953, 4507, -5], [true, true, true, true, false, true], "ocean"));
}

#[test]
fn gives_values_that_are_plausible() {
    let mut fake = Fake::default();

    for _ in 0..200 {
        let (email, date) = (fake.email(), fake.date());

        assert_eq!(fake.name().split(' ').count(), 2);
        assert!(email.ends_with("@example.com") && !email.starts_with('.'), "{email}");
        assert!(("2026-01-01".."2027").contains(&date.as_str()) && date.len() == 10, "{date}");
    }
}

#[test]
fn writes_a_sentence_of_some_words() {
    let sentence = Fake::default().sentence(4);

    assert_eq!(sentence.split(' ').count(), 4);
    assert!(sentence.starts_with(|letter: char| letter.is_ascii_uppercase()) && sentence.ends_with('.'), "{sentence}");
    assert_eq!(Fake::default().sentence(0), ".");
}

#[test]
fn stays_between_two_numbers() {
    let mut fake = Fake::default();
    let mut numbers: Vec<_> = (0..200).map(|_| fake.number(-1, 1)).collect();
    numbers.sort_unstable();
    numbers.dedup();

    assert_eq!(numbers, [-1, 0, 1]);
    assert_eq!((fake.number(5, 1), fake.number(7, 7)), (5, 7));
    assert!(fake.number(i64::MIN, i64::MAX) < i64::MAX);
}

#[test]
fn picks_each_value() {
    let mut fake = Fake::default();
    let picked: Vec<_> = (0..50).filter_map(|_| fake.pick(&["draft", "published"])).collect();
    let is_true = (0..50).filter(|_| fake.boolean()).count();

    assert!(picked.contains(&&"draft") && picked.contains(&&"published"));
    assert!((1..50).contains(&is_true));
    assert_eq!(fake.pick::<u8>(&[]), None);
}
