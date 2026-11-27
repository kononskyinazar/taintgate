#[test]
fn bypassing_approval_does_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
