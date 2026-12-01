use garita_core::clean_tree::{How, Unclean, git_supported, unclean};

#[test]
fn git_older_than_2_40_cannot_judge_a_clean_tree() {
    for old in [
        "git version 2.39.5 (Apple Git-154)",
        "git version 1.9.0",
        "nonsense",
    ] {
        let why = git_supported(old).unwrap_err();
        assert!(why.contains("2.40"), "{why}");
    }
    for new in [
        "git version 2.40.0",
        "git version 2.53.0.windows.1",
        "git version 3.0.0",
    ] {
        assert_eq!(git_supported(new), Ok(()), "{new}");
    }
}

#[test]
fn an_ignored_ignore_or_attributes_file_is_unclean_and_other_ignored_files_are_not() {
    let status = b"!! build/\0!! src/new.rs\0!! src/.gitignore\0!! a/.gitattributes\0";
    assert_eq!(
        unclean(status).unwrap(),
        [
            Unclean {
                path: b"src/.gitignore".to_vec(),
                how: How::IgnoredControl,
            },
            Unclean {
                path: b"a/.gitattributes".to_vec(),
                how: How::IgnoredControl,
            },
        ]
    );
}
