use rstest::rstest;

use crate::ForgeKind;
use crate::images::{image_host_allowed, image_token_allowed, image_url, public_host};

const LAB: &str = "https://gitlab.example.com";
const SECRET: &str = "0123456789abcdef0123456789abcdef";

#[rstest]
#[case::relative_upload(
    LAB,
    "/uploads/0123456789abcdef0123456789abcdef/shot.png",
    Some(
        "https://gitlab.example.com/api/v4/projects/group%2Fsub%2Fproj/uploads/0123456789abcdef0123456789abcdef/shot.png"
    )
)]
#[case::encoded_name(
    LAB,
    "/uploads/0123456789abcdef0123456789abcdef/my%20shot.png",
    Some(
        "https://gitlab.example.com/api/v4/projects/group%2Fsub%2Fproj/uploads/0123456789abcdef0123456789abcdef/my%20shot.png"
    )
)]
#[case::web_url_of_the_project(
    LAB,
    "https://gitlab.example.com/other/proj/uploads/0123456789abcdef0123456789abcdef/a.png",
    Some(
        "https://gitlab.example.com/api/v4/projects/other%2Fproj/uploads/0123456789abcdef0123456789abcdef/a.png"
    )
)]
#[case::project_id_form(
    LAB,
    "https://gitlab.example.com/-/project/42/uploads/0123456789abcdef0123456789abcdef/a.png",
    Some(
        "https://gitlab.example.com/api/v4/projects/42/uploads/0123456789abcdef0123456789abcdef/a.png"
    )
)]
#[case::relative_root(
    "https://host.example/gitlab",
    "/uploads/0123456789abcdef0123456789abcdef/a.png",
    Some(
        "https://host.example/gitlab/api/v4/projects/group%2Fsub%2Fproj/uploads/0123456789abcdef0123456789abcdef/a.png"
    )
)]
#[case::other_host_untouched(LAB, "https://img.example/a.png", Some("https://img.example/a.png"))]
#[case::instance_path(
    LAB,
    "/group/proj/-/raw/main/a.png",
    Some("https://gitlab.example.com/group/proj/-/raw/main/a.png")
)]
#[case::data_url(LAB, "data:image/png;base64,AAAA", None)]
#[case::file_url(LAB, "file:///etc/passwd", None)]
#[case::bare_relative(LAB, "docs/a.png", None)]
#[case::dot_dot(LAB, "/uploads/0123456789abcdef0123456789abcdef/../../x", None)]
#[case::group_upload(
    LAB,
    "https://gitlab.example.com/groups/g/-/uploads/0123456789abcdef0123456789abcdef/a.png",
    Some("https://gitlab.example.com/groups/g/-/uploads/0123456789abcdef0123456789abcdef/a.png")
)]
fn gitlab_image_sources_resolve(
    #[case] base: &str,
    #[case] src: &str,
    #[case] expected: Option<&str>,
) {
    assert_eq!(
        image_url(ForgeKind::GitLab, base, "group/sub/proj", src).as_deref(),
        expected
    );
}

#[rstest]
#[case::attachment(
    "https://github.com/user-attachments/assets/abc",
    Some("https://github.com/user-attachments/assets/abc")
)]
#[case::relative("/o/r/assets/1/abc", Some("https://github.com/o/r/assets/1/abc"))]
#[case::protocol_relative("//example.com/a.png", Some("https://example.com/a.png"))]
fn github_image_sources_resolve(#[case] src: &str, #[case] expected: Option<&str>) {
    assert_eq!(
        image_url(ForgeKind::GitHub, "https://github.com", "o/r", src).as_deref(),
        expected
    );
}

#[rstest]
#[case::gitlab_upload_api(
    ForgeKind::GitLab,
    LAB,
    "https://gitlab.example.com/api/v4/projects/42/uploads/s/a.png",
    true
)]
#[case::gitlab_other_api(
    ForgeKind::GitLab,
    LAB,
    "https://gitlab.example.com/api/v4/projects/42/repository/files/x",
    false
)]
#[case::gitlab_web(
    ForgeKind::GitLab,
    LAB,
    "https://gitlab.example.com/g/p/uploads/s/a.png",
    false
)]
#[case::gitlab_other_host(
    ForgeKind::GitLab,
    LAB,
    "https://evil.example/api/v4/projects/42/uploads/s/a.png",
    false
)]
#[case::github_attachment(
    ForgeKind::GitHub,
    "https://github.com",
    "https://github.com/user-attachments/assets/abc",
    true
)]
#[case::github_repo_asset(
    ForgeKind::GitHub,
    "https://github.com",
    "https://github.com/o/r/assets/1/abc",
    true
)]
#[case::github_page(
    ForgeKind::GitHub,
    "https://github.com",
    "https://github.com/settings/tokens",
    false
)]
#[case::github_cdn(
    ForgeKind::GitHub,
    "https://github.com",
    "https://private-user-images.githubusercontent.com/a.png",
    false
)]
fn the_token_goes_only_to_upload_paths(
    #[case] kind: ForgeKind,
    #[case] base: &str,
    #[case] url: &str,
    #[case] allowed: bool,
) {
    assert_eq!(image_token_allowed(kind, base, url), allowed);
}

#[test]
fn the_secret_is_kept_verbatim() {
    let url = image_url(
        ForgeKind::GitLab,
        LAB,
        "p",
        &format!("/uploads/{SECRET}/a.png?x=1"),
    )
    .unwrap();
    assert!(url.ends_with(&format!("/uploads/{SECRET}/a.png")));
}

#[rstest]
#[case::public("https://img.example.com/a.png", true)]
#[case::public_ip("https://93.184.216.34/a.png", true)]
#[case::localhost("http://localhost:8080/a", false)]
#[case::loopback("http://127.0.0.1:8080/admin", false)]
#[case::decimal_loopback("http://2130706433/", false)]
#[case::private("http://10.0.0.5/a", false)]
#[case::private_172("http://172.20.1.1/a", false)]
#[case::private_192("http://192.168.1.1/a", false)]
#[case::link_local("http://169.254.169.254/latest/meta-data", false)]
#[case::cgnat("http://100.64.0.1/a", false)]
#[case::v6_loopback("http://[::1]/a", false)]
#[case::v6_unique_local("http://[fd00::1]/a", false)]
#[case::v6_mapped_private("http://[::ffff:10.0.0.1]/a", false)]
#[case::single_label("http://intranet/a", false)]
#[case::dot_local("http://printer.local/a", false)]
#[case::trailing_dot("http://localhost./a", false)]
fn only_public_hosts_count_as_public(#[case] url: &str, #[case] public: bool) {
    assert_eq!(public_host(&url::Url::parse(url).unwrap()), public);
}

#[test]
fn the_forge_itself_may_be_private() {
    let url =
        url::Url::parse("https://gitlab.corp.internal/api/v4/projects/1/uploads/s/a.png").unwrap();
    assert!(!public_host(&url));
    assert!(image_host_allowed(
        &url,
        &["https://gitlab.corp.internal".into()]
    ));
    assert!(!image_host_allowed(
        &url,
        &["https://gitlab.example.com".into()]
    ));
}
