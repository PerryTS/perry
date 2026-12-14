import {
    getDeviceIdiom, hapticPlay, isDarkMode, keychainDelete, keychainGet, keychainSave,
    notificationRegisterRemote, notificationSend, openURL, preferencesGet, preferencesSet, shareUrl,
} from "perry/system";

const seen = preferencesGet("theme");
console.log(`theme=[${seen}] size=[${preferencesGet("size")}] token=[${keychainGet("token")}]`);
preferencesSet("theme", "dark");
preferencesSet("size", 14);
keychainSave("token", "s3cr3t 🙂");
keychainSave("gone", "x");
keychainDelete("gone");
console.log(`theme=[${preferencesGet("theme")}] size=${typeof preferencesGet("size")} gone=[${keychainGet("gone")}]`);
console.log(`dark=${isDarkMode()} idiom=${getDeviceIdiom()}`);
if (!seen) {
    openURL("https://example.com/a");
    shareUrl("https://example.com/b", "Title");
    shareUrl("https://example.com/c");
    hapticPlay("error");
    hapticPlay("unknown");
    notificationSend("Done", "All built");
    notificationRegisterRemote(() => console.log("never"));
}
