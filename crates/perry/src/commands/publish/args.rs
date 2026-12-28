use super::*;

#[derive(Args, Debug)]
#[command(after_help = "\
Examples:
  perry publish macos --notarize
  perry publish android")]
pub struct PublishArgs {
    /// Platform to publish for
    #[arg(value_enum)]
    pub platform: Option<Platform>,

    /// C library for Linux: glibc (default) or musl, which makes a fully static program
    #[arg(long, help_heading = "Build")]
    pub libc: Option<String>,

    /// Oldest processor the program must run on, such as x86-64-v2
    #[arg(long, value_name = "CPU", help_heading = "Build")]
    pub march: Option<String>,

    /// Address of the build server
    #[arg(
        long,
        default_value = "https://hub.perryts.com",
        value_name = "URL",
        help_heading = "Build"
    )]
    pub server: Option<String>,

    /// Perry Hub license key (or PERRY_LICENSE_KEY)
    #[arg(long, value_name = "KEY")]
    pub license_key: Option<String>,

    /// Apple Developer team
    #[arg(long, value_name = "ID", help_heading = "Apple signing")]
    pub apple_team_id: Option<String>,

    /// Signing identity, such as "Developer ID Application: ..."
    #[arg(long, value_name = "NAME", help_heading = "Apple signing")]
    pub apple_identity: Option<String>,

    /// App Store Connect key (.p8)
    #[arg(long, value_name = "FILE", help_heading = "Apple signing")]
    pub apple_p8_key: Option<PathBuf>,

    /// Number of the App Store Connect key
    #[arg(long, value_name = "ID", help_heading = "Apple signing")]
    pub apple_key_id: Option<String>,

    /// Issuer of the App Store Connect key
    #[arg(long, value_name = "ID", help_heading = "Apple signing")]
    pub apple_issuer_id: Option<String>,

    /// Signing certificate (.p12); its password comes from PERRY_APPLE_CERTIFICATE_PASSWORD
    #[arg(long, value_name = "FILE", help_heading = "Apple signing")]
    pub certificate: Option<PathBuf>,

    /// Provisioning profile (.mobileprovision)
    #[arg(long, value_name = "FILE", help_heading = "Apple signing")]
    pub provisioning_profile: Option<PathBuf>,

    /// Keystore (.jks or .keystore)
    #[arg(long, value_name = "FILE", help_heading = "Android signing")]
    pub android_keystore: Option<PathBuf>,

    /// Password of the keystore
    #[arg(long, value_name = "PASSWORD", help_heading = "Android signing")]
    pub android_keystore_password: Option<String>,

    /// Name of the key in the keystore
    #[arg(long, value_name = "NAME", help_heading = "Android signing")]
    pub android_key_alias: Option<String>,

    /// Password of the key (default: the keystore password)
    #[arg(long, value_name = "PASSWORD", help_heading = "Android signing")]
    pub android_key_password: Option<String>,

    /// Google Play service account key (.json)
    #[arg(long, value_name = "FILE", help_heading = "Android signing")]
    pub google_play_key: Option<PathBuf>,

    /// Project directory
    #[arg(long, default_value = ".", value_name = "DIR")]
    pub project: PathBuf,

    /// Do not download the finished app
    #[arg(long)]
    pub no_download: bool,

    /// Directory for the finished app
    #[arg(short, long, default_value = "dist", value_name = "DIR")]
    pub output: PathBuf,

    /// Skip the security scan of the source
    #[arg(long)]
    pub skip_audit: bool,

    /// Has no effect
    #[arg(long, hide = true)]
    pub skip_verify: bool,

    /// Lowest security grade to publish: A, B, C or D
    #[arg(
        long,
        default_value = "C",
        value_name = "GRADE",
        help_heading = "Security checks"
    )]
    pub audit_fail_on: String,

    /// Address of the scan service
    #[arg(
        long,
        default_value = "https://verify.perryts.com",
        value_name = "URL",
        help_heading = "Security checks"
    )]
    pub verify_url: String,

    /// Make a notarized DMG for macOS instead of uploading to the App Store
    #[arg(long)]
    pub notarize: bool,
}
