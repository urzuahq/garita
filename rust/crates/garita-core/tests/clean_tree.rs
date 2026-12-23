use garita_core::clean_tree::{How, Unclean, git_supported, unclean};

#[test]
fn git_older_than_2_41_cannot_judge_a_clean_tree() {
    for old in [
        "git version 2.39.5 (Apple Git-154)",
        "git version 2.40.1",
        "git version 1.9.0",
        "nonsense",
    ] {
        let why = git_supported(old).unwrap_err();
        assert!(why.contains("2.41"), "{why}");
    }
    for new in [
        "git version 2.41.0",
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

#[test]
fn an_ignored_control_file_in_any_case_is_unclean() {
    let status = b"!! src/.GITIGNORE\0!! .GitAttributes\0";
    let found = unclean(status).unwrap();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().all(|u| u.how == How::IgnoredControl));
}

#[test]
fn every_path_status_lists_is_read_back() {
    let status = b" M a.txt\0R  to.txt\0from.txt\0!! build/\0?? src/new\xff\0";
    assert_eq!(
        garita_core::clean_tree::listed(status).unwrap(),
        [
            b"a.txt".to_vec(),
            b"to.txt".to_vec(),
            b"build/".to_vec(),
            b"src/new\xff".to_vec()
        ]
    );
}

#[test]
fn a_control_files_message_says_how_it_was_found_and_not_what_git_does_with_it() {
    let listed = How::IgnoredControl.describe();
    let probed = How::UnlistedControl.describe();
    assert!(listed.contains("an ignore rule hides it"), "{listed}");
    assert!(probed.contains("`git status` does not list"), "{probed}");
    for message in [listed, probed] {
        assert!(!message.contains("git reads"), "{message}");
    }
}
