use rstest::rstest;

use crate::moved::{MovedBlock, MovedSpan, detect};

#[test]
fn detects_exact_cross_file_move_with_reindentation() {
    let old_file = "\
diff --git a/src/old.rs b/src/old.rs
--- a/src/old.rs
+++ b/src/old.rs
@@ -10,8 +10,2 @@
 fn keep() {}
-fn parse_token(raw: &str) -> Result<Token, Error> {
-    let header = decode_header(raw)?;
-    let claims = decode_claims(raw)?;
-    verify_signature(&header, &claims)?;
-    Ok(Token { header, claims })
-}
 fn after() {}
";
    let new_file = "\
diff --git a/src/new.rs b/src/new.rs
--- /dev/null
+++ b/src/new.rs
@@ -0,0 +1,8 @@
+impl Auth {
+    fn parse_token(raw: &str) -> Result<Token, Error> {
+        let header = decode_header(raw)?;
+        let claims = decode_claims(raw)?;
+        verify_signature(&header, &claims)?;
+        Ok(Token { header, claims })
+    }
+}
";
    assert_eq!(
        detect(&[old_file, new_file]),
        vec![MovedBlock {
            from: MovedSpan {
                file: 0,
                start: 11,
                end: 16,
            },
            to: MovedSpan {
                file: 1,
                start: 2,
                end: 7,
            },
            edited: false,
        }]
    );
}

#[test]
fn detects_moved_block_with_edits_in_the_middle_and_edges() {
    let old_file = "\
diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,11 +1,1 @@
-fn validate_request(req: &Request) -> Result<(), AuthError> {
-    let token = req.bearer_token().ok_or(AuthError::Missing)?;
-    let claims = decode_claims(token)?;
-    if claims.expired() {
-        return Err(AuthError::Expired);
-    }
-    let role = lookup_role(&claims.subject)?;
-    ensure_allowed(role, req.path())?;
-    Ok(())
-}
 fn stay() {}
";
    let new_file = "\
diff --git a/src/b.rs b/src/b.rs
--- a/src/b.rs
+++ b/src/b.rs
@@ -20,1 +20,11 @@
 fn existing() {}
+pub fn validate_request(ctx: &Context, req: &Request) -> Result<(), AuthError> {
+    let token = req.bearer_token().ok_or(AuthError::Missing)?;
+    let claims = decode_claims(token)?;
+    if claims.expired_at(ctx.now()) {
+        return Err(AuthError::Expired);
+    }
+    let role = lookup_role(&claims.subject)?;
+    ensure_allowed(role, req.path())?;
+    Ok(())
+}
";
    assert_eq!(
        detect(&[old_file, new_file]),
        vec![MovedBlock {
            from: MovedSpan {
                file: 0,
                start: 1,
                end: 10,
            },
            to: MovedSpan {
                file: 1,
                start: 21,
                end: 30,
            },
            edited: true,
        }]
    );
}

#[test]
fn detects_move_within_same_file_across_separate_hunks() {
    let patch = "\
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,7 +1,2 @@
 fn top() {}
-fn helper_one(value: usize) -> usize {
-    let doubled = value.saturating_mul(2);
-    let shifted = doubled.saturating_add(1);
-    shifted.min(1024)
-}
 fn middle() {}
@@ -50,2 +45,7 @@
 fn bottom() {}
+fn helper_one(value: usize) -> usize {
+    let doubled = value.saturating_mul(2);
+    let shifted = doubled.saturating_add(1);
+    shifted.min(1024)
+}
 fn end() {}
";
    assert_eq!(
        detect(&[patch]),
        vec![MovedBlock {
            from: MovedSpan {
                file: 0,
                start: 2,
                end: 6,
            },
            to: MovedSpan {
                file: 0,
                start: 46,
                end: 50,
            },
            edited: false,
        }]
    );
}

#[test]
fn ignores_reindentation_in_place_within_same_change() {
    let patch = "\
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,7 +1,9 @@
 fn run(enabled: bool) {
-    let header = decode_header(raw)?;
-    let claims = decode_claims(raw)?;
-    verify_signature(&header, &claims)?;
-    persist_session(&header, &claims)?;
+    if enabled {
+        let header = decode_header(raw)?;
+        let claims = decode_claims(raw)?;
+        verify_signature(&header, &claims)?;
+        persist_session(&header, &claims)?;
+    }
 }
";
    assert!(detect(&[patch]).is_empty());
}

#[rstest]
#[case::too_few_lines(
    "\
diff --git a/a.rs b/a.rs
@@ -1,3 +1,0 @@
-let alpha = compute_something_very_long_one();
-let beta = compute_something_very_long_two();
-let gamma = compute_something_very_long_three();
",
    "\
diff --git a/b.rs b/b.rs
@@ -0,0 +1,3 @@
+let alpha = compute_something_very_long_one();
+let beta = compute_something_very_long_two();
+let gamma = compute_something_very_long_three();
"
)]
#[case::too_few_characters_boilerplate(
    "\
diff --git a/a.rs b/a.rs
@@ -1,5 +1,0 @@
-        }
-    }
-    Ok(())
-}
-
",
    "\
diff --git a/b.rs b/b.rs
@@ -0,0 +1,5 @@
+        }
+    }
+    Ok(())
+}
+
"
)]
fn ignores_small_or_trivial_blocks(#[case] old_file: &str, #[case] new_file: &str) {
    assert!(detect(&[old_file, new_file]).is_empty());
}

#[test]
fn splits_one_removed_block_moved_into_two_different_files() {
    let old_file = "\
diff --git a/src/all.rs b/src/all.rs
@@ -1,10 +1,0 @@
-fn first_service(input: &str) -> Result<String, Error> {
-    let trimmed = input.trim();
-    let parsed = parse_first(trimmed)?;
-    Ok(format_first(parsed))
-}
-fn second_service(input: &str) -> Result<String, Error> {
-    let trimmed = input.trim();
-    let parsed = parse_second(trimmed)?;
-    Ok(format_second(parsed))
-}
";
    let first_new = "\
diff --git a/src/first.rs b/src/first.rs
@@ -0,0 +1,5 @@
+fn first_service(input: &str) -> Result<String, Error> {
+    let trimmed = input.trim();
+    let parsed = parse_first(trimmed)?;
+    Ok(format_first(parsed))
+}
";
    let second_new = "\
diff --git a/src/second.rs b/src/second.rs
@@ -0,0 +1,5 @@
+fn second_service(input: &str) -> Result<String, Error> {
+    let trimmed = input.trim();
+    let parsed = parse_second(trimmed)?;
+    Ok(format_second(parsed))
+}
";
    assert_eq!(
        detect(&[old_file, first_new, second_new]),
        vec![
            MovedBlock {
                from: MovedSpan {
                    file: 0,
                    start: 1,
                    end: 5,
                },
                to: MovedSpan {
                    file: 1,
                    start: 1,
                    end: 5,
                },
                edited: false,
            },
            MovedBlock {
                from: MovedSpan {
                    file: 0,
                    start: 6,
                    end: 10,
                },
                to: MovedSpan {
                    file: 2,
                    start: 1,
                    end: 5,
                },
                edited: false,
            },
        ]
    );
}

#[test]
fn does_not_absorb_unrelated_lines_next_to_moved_block() {
    let old_file = "\
diff --git a/src/a.rs b/src/a.rs
@@ -1,6 +1,0 @@
-const OLD_LIMIT: usize = 99;
-fn parse_token(raw: &str) -> Result<Token, Error> {
-    let header = decode_header(raw)?;
-    let claims = decode_claims(raw)?;
-    Ok(Token { header, claims })
-}
";
    let new_file = "\
diff --git a/src/b.rs b/src/b.rs
@@ -0,0 +1,6 @@
+use crate::jwt::Token;
+fn parse_token(raw: &str) -> Result<Token, Error> {
+    let header = decode_header(raw)?;
+    let claims = decode_claims(raw)?;
+    Ok(Token { header, claims })
+}
";
    assert_eq!(
        detect(&[old_file, new_file]),
        vec![MovedBlock {
            from: MovedSpan {
                file: 0,
                start: 2,
                end: 6,
            },
            to: MovedSpan {
                file: 1,
                start: 2,
                end: 6,
            },
            edited: false,
        }]
    );
}

#[test]
fn skips_repetitive_boilerplate_appearing_many_times() {
    let mut old_file = String::from("diff --git a/a.rs b/a.rs\n@@ -1,50 +1,0 @@\n");
    let mut new_file = String::from("diff --git a/b.rs b/b.rs\n@@ -0,0 +1,50 @@\n");
    for _ in 0..10 {
        old_file.push_str(
            "-fn repeated_boilerplate_stub(input: usize) -> usize {\n\
             -    let first = input.saturating_add(10);\n\
             -    let second = first.saturating_mul(2);\n\
             -    second.saturating_sub(3)\n\
             -}\n",
        );
        new_file.push_str(
            "+fn repeated_boilerplate_stub(input: usize) -> usize {\n\
             +    let first = input.saturating_add(10);\n\
             +    let second = first.saturating_mul(2);\n\
             +    second.saturating_sub(3)\n\
             +}\n",
        );
    }
    assert!(detect(&[&old_file, &new_file]).is_empty());
}

#[test]
fn absorbs_edited_signature_even_when_many_imports_precede_it_in_new_file() {
    let old_file = "\
diff --git a/src/a.rs b/src/a.rs
@@ -1,6 +1,1 @@
-fn parse_token(raw: &str) -> Result<Token, Error> {
-    let header = decode_header(raw)?;
-    let claims = decode_claims(raw)?;
-    verify_signature(&header, &claims)?;
-    Ok(Token { header, claims })
-}
 fn stay() {}
";
    let new_file = "\
diff --git a/src/b.rs b/src/b.rs
@@ -0,0 +1,11 @@
+use crate::jwt::Header;
+use crate::jwt::Claims;
+use crate::jwt::Token;
+use crate::error::Error;
+impl Auth {
+    pub fn parse_token(raw: &str) -> Result<Token, Error> {
+        let header = decode_header(raw)?;
+        let claims = decode_claims(raw)?;
+        verify_signature(&header, &claims)?;
+        Ok(Token { header, claims })
+    }
+}
";
    assert_eq!(
        detect(&[old_file, new_file]),
        vec![MovedBlock {
            from: MovedSpan {
                file: 0,
                start: 1,
                end: 6,
            },
            to: MovedSpan {
                file: 1,
                start: 6,
                end: 11,
            },
            edited: true,
        }]
    );
}

#[test]
fn does_not_crosscross_two_identical_blocks_reindented_in_place() {
    let file_a = "\
diff --git a/src/a.rs b/src/a.rs
@@ -1,6 +1,8 @@
 fn first(enabled: bool) {
-    let header = decode_header(raw)?;
-    let claims = decode_claims(raw)?;
-    verify_signature(&header, &claims)?;
-    persist_session(&header, &claims)?;
+    if enabled {
+        let header = decode_header(raw)?;
+        let claims = decode_claims(raw)?;
+        verify_signature(&header, &claims)?;
+        persist_session(&header, &claims)?;
+    }
 }
";
    let file_b = "\
diff --git a/src/b.rs b/src/b.rs
@@ -1,6 +1,8 @@
 fn second(enabled: bool) {
-    let header = decode_header(raw)?;
-    let claims = decode_claims(raw)?;
-    verify_signature(&header, &claims)?;
-    persist_session(&header, &claims)?;
+    if enabled {
+        let header = decode_header(raw)?;
+        let claims = decode_claims(raw)?;
+        verify_signature(&header, &claims)?;
+        persist_session(&header, &claims)?;
+    }
 }
";
    assert!(detect(&[file_a, file_b]).is_empty());
}

#[test]
fn malformed_max_line_hunk_header_does_not_overflow() {
    let patch = "\
diff --git a/src/a.rs b/src/a.rs
@@ -4294967295,2 +1,0 @@
-let alpha = compute_something_very_long_one();
-let beta = compute_something_very_long_two();
";
    assert!(detect(&[patch]).is_empty());
}

#[test]
fn recovers_moved_block_whose_first_three_lines_are_common_boilerplate() {
    let mut noise = String::from("diff --git a/src/noise.rs b/src/noise.rs\n@@ -0,0 +1,30 @@\n");
    for _ in 0..10 {
        noise.push_str(
            "+#[derive(Debug, Clone, PartialEq, Eq)]\n\
             +#[allow(dead_code)]\n\
             +pub struct CommonHeader {\n",
        );
    }
    let old_file = "\
diff --git a/src/old.rs b/src/old.rs
@@ -1,7 +1,0 @@
-#[derive(Debug, Clone, PartialEq, Eq)]
-#[allow(dead_code)]
-pub struct CommonHeader {
-    pub unique_session_identifier: String,
-    pub unique_expiration_epoch: i64,
-    pub unique_issuer_fingerprint: u64,
-}
";
    let new_file = "\
diff --git a/src/new.rs b/src/new.rs
@@ -0,0 +1,7 @@
+#[derive(Debug, Clone, PartialEq, Eq)]
+#[allow(dead_code)]
+pub struct CommonHeader {
+    pub unique_session_identifier: String,
+    pub unique_expiration_epoch: i64,
+    pub unique_issuer_fingerprint: u64,
+}
";
    assert_eq!(
        detect(&[&noise, old_file, new_file]),
        vec![MovedBlock {
            from: MovedSpan {
                file: 1,
                start: 1,
                end: 7,
            },
            to: MovedSpan {
                file: 2,
                start: 1,
                end: 7,
            },
            edited: false,
        }]
    );
}
