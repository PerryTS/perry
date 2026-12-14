import {
    audioGetLevel, audioGetPeak, audioGetWaveform, getDeviceModel, getLocale,
    keychainGet, keychainSave, preferencesGet, preferencesSet,
} from "perry/system";

const show = (value: unknown) => `${typeof value}:${value}`;
console.log(`locale ${getLocale()}`);
console.log(`model ${getDeviceModel()}`);
console.log(`preference ${show(preferencesGet("size"))}`);
preferencesSet("size", 14.5);
console.log(`preference ${show(preferencesGet("size"))}`);
preferencesSet("size", "big");
console.log(`preference ${show(preferencesGet("size"))}`);
preferencesSet("size", 3);
console.log(`preference ${show(preferencesGet("size"))}`);
console.log(`keychain ${show(keychainGet("token"))}`);
keychainSave("token", "");
console.log(`keychain ${show(keychainGet("token"))}`);
console.log(`level ${show(audioGetLevel())}`);
console.log(`peak ${show(audioGetPeak())}`);
console.log(`waveform ${JSON.stringify(audioGetWaveform(3))} ${(audioGetWaveform(1000) as unknown as number[]).length}`);
