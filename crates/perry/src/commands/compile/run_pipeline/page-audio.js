// `perry/audio`, `perry/media` and the `perry/system` microphone, asked for by
// `perry_runtime::web_audio`. Handles, clamps and states match the native hosts.
function createPageAudio(host) {
    const SOUND = 1, VOICE = 0x10000001, BUS = 0x20000001, WAVE = 256;
    const sounds = [], voices = [], buses = [], players = [];
    let serial = 0;
    let context, master, suspended = false, result = "", recorded = new Uint8Array(0);

    const insert = (list, entry) => {
        const free = list.indexOf(null);
        if (free >= 0) { list[free] = entry; return free; }
        return list.push(entry) - 1;
    };
    const clamp = (value, low, high) => Math.min(high, Math.max(low, value || 0));
    const soundOf = handle => sounds[handle - SOUND];
    const voiceOf = handle => handle >= VOICE && handle < BUS ? voices[handle - VOICE] : undefined;
    const busOf = handle => handle >= BUS ? buses[handle - BUS] : undefined;

    function graph() {
        if (context) return context;
        context = new AudioContext();
        master = context.createGain();
        master.connect(context.destination);
        // Autoplay policy starts a context suspended until the user acts.
        for (const type of ["pointerdown", "keydown"]) {
            addEventListener(type, () => { if (!suspended) context.resume(); }, true);
        }
        return context;
    }

    function ramp(param, value, ms) {
        const now = graph().currentTime;
        const from = param.value;
        param.cancelScheduledValues(now);
        if (ms > 0) {
            param.setValueAtTime(from, now);
            param.linearRampToValueAtTime(value, now + ms / 1000);
        } else {
            param.setValueAtTime(value, now);
            param.value = value;
        }
    }

    // Muted and, while any bus is soloed, unrelated buses are silent.
    function silenced(bus) {
        if (bus.muted) return true;
        const audible = new Set();
        for (let each of buses) {
            if (!each?.soloed) continue;
            for (; each && !audible.has(each); each = busOf(each.parent)) audible.add(each);
        }
        return audible.size > 0 && !audible.has(bus);
    }

    function mix() {
        for (const bus of buses) if (bus) ramp(bus.node.gain, silenced(bus) ? 0 : bus.volume, 0);
    }

    function position(voice) {
        const at = voice.paused ? voice.offset
            : voice.offset + Math.max(0, context.currentTime - voice.since) * voice.rate;
        return voice.loop ? at % voice.buffer.duration : at;
    }

    function begin(voice) {
        const source = context.createBufferSource();
        source.buffer = voice.buffer;
        source.loop = voice.loop;
        source.playbackRate.value = voice.rate;
        source.connect(voice.pan);
        source.onended = () => {
            if (voice.source !== source) return;
            release(voices.indexOf(voice), "ended");
        };
        voice.source = source;
        voice.since = context.currentTime;
        source.start(0, voice.loop ? voice.offset % voice.buffer.duration : voice.offset);
    }

    function halt(voice) {
        const source = voice.source;
        voice.source = null;
        source?.stop();
    }

    // The guest holds an `onEnded` callback until it hears either word.
    function release(index, outcome = "drop") {
        const voice = voices[index];
        if (!voice) return;
        clearTimeout(voice.stopping);
        halt(voice);
        voice.gain.disconnect();
        voices[index] = null;
        if (voice.listener) host.emit?.(voice.listener, outcome + " " + voice.serial);
    }

    function fade(handle, volume, ms, stop) {
        const target = clamp(volume, 0, 1), voice = voiceOf(handle);
        if (handle === 0) { graph(); ramp(master.gain, target, ms); }
        else if (voice) {
            clearTimeout(voice.stopping);
            ramp(voice.gain.gain, target, ms);
            if (stop) voice.stopping = setTimeout(() => release(voices.indexOf(voice)), Math.max(0, ms));
        } else if (busOf(handle)) {
            const bus = busOf(handle);
            bus.volume = target;
            if (!silenced(bus)) ramp(bus.node.gain, target, ms);
        } else if (soundOf(handle)) soundOf(handle).volume = target;
    }

    function stop(handle, ms) {
        const voice = voiceOf(handle);
        if (voice) {
            if (ms > 0) fade(handle, 0, ms, true);
            else release(handle - VOICE);
        } else if (soundOf(handle)) {
            voices.forEach((each, index) => each?.sound === handle && release(index));
        }
    }

    async function load(path, bus) {
        // As miniaudio: a bus that does not exist loads nothing.
        if (bus && !busOf(bus)) return 0;
        try {
            const response = await fetch(path);
            if (!response.ok) return 0;
            const buffer = await graph().decodeAudioData(await response.arrayBuffer());
            return SOUND + insert(sounds, { buffer, bus, volume: 1 });
        } catch (error) {
            console.error("web-runtime: loadSound " + path + ": " + error.message);
            return 0;
        }
    }

    const state = player => {
        const element = player.element;
        if (element.ended) return "ended";
        if (element.error) return "error";
        if (!player.started) return element.readyState >= 2 ? "ready" : "loading";
        if (element.paused) return "paused";
        return element.readyState >= 3 ? "playing" : "loading";
    };
    const seconds = value => Number.isFinite(value) ? value : 0;
    let polling;
    function poll() {
        players.forEach((player, index) => {
            if (!player) return;
            const now = state(player), handle = index + 1;
            if (now !== player.state) {
                player.state = now;
                if (player.onState) host.emit?.(player.onState, "state " + handle + " " + now);
            }
            if (player.onTime && (now === "playing" || now === "loading")) {
                host.emit?.(player.onTime, ["time", handle, seconds(player.element.currentTime),
                    seconds(player.element.duration)].join(" "));
            }
        });
    }

    function nowPlaying(player, title, artist, album, artwork) {
        if (!navigator.mediaSession) return;
        navigator.mediaSession.metadata = new MediaMetadata({
            title, artist, album, artwork: artwork ? [{ src: artwork }] : [],
        });
        navigator.mediaSession.setActionHandler("play", () => media.play(player));
        navigator.mediaSession.setActionHandler("pause", () => player.element.pause());
    }

    const media = {
        play(player) {
            player.started = true;
            player.element.play().catch(error => console.error("web-runtime: " + error.message));
        },
        pause: player => player.element.pause(),
        stop(player) {
            player.element.pause();
            player.element.currentTime = 0;
            player.started = false;
        },
        seek: (player, at) => { player.element.currentTime = Math.max(0, +at || 0); },
        volume: (player, value) => { player.element.volume = clamp(+value, 0, 1); },
        rate(player, value) {
            if (+value > 0) player.element.playbackRate = clamp(+value, 0.0625, 16);
            else player.element.pause();
        },
        time: player => seconds(player.element.currentTime),
        duration: player => seconds(player.element.duration),
        state,
        onState: (player, listener) => { player.onState = +listener; },
        onTime: (player, listener) => { player.onTime = +listener; },
        nowPlaying,
        destroy(player) {
            player.element.pause();
            player.element.removeAttribute("src");
            player.element.load();
            players[players.indexOf(player)] = null;
        },
    };

    // The microphone meter of `perry_ui::sound_level`: A weighting, 125 ms "fast" average.
    function aWeighting(rate) {
        const sections = [[20.598997, 1], [20.598997, 1], [107.65265, 1], [737.86223, 1], [12194.217, 0], [12194.217, 0]]
            .map(([frequency, high]) => {
                const k = 2 * rate, w = 2 * Math.PI * frequency, d = k + w;
                return { b0: (high ? k : 1) / d, b1: (high ? -k : 1) / d, a1: (w - k) / d, x: 0, y: 0 };
            });
        const at = 2 * Math.PI * 1000 / rate, c = Math.cos(at), s = -Math.sin(at);
        const gain = 1 / sections.reduce((product, f) => product
            * Math.hypot(f.b0 + f.b1 * c, f.b1 * s) / Math.hypot(1 + f.a1 * c, f.a1 * s), 1);
        return sample => sections.reduce((x, f) => {
            const y = f.b0 * x + f.b1 * f.x - f.a1 * f.y;
            f.x = x;
            f.y = y;
            return y;
        }, sample * gain);
    }

    let mic, level = 0, peak = 0, filename = "";
    const wave = new Float64Array(WAVE);
    let written = 0;

    async function record() {
        if (mic) return 1;
        let stream, input;
        try {
            stream = await navigator.mediaDevices.getUserMedia({ audio: true });
            input = new AudioContext();
            await input.resume();
            const analyser = input.createAnalyser();
            analyser.fftSize = 1024;
            input.createMediaStreamSource(stream).connect(analyser);
            const samples = new Float32Array(analyser.fftSize), weigh = aWeighting(input.sampleRate);
            const alpha = 1 - Math.exp(-1 / (input.sampleRate * 0.125));
            let square = 0;
            const timer = setInterval(() => {
                analyser.getFloatTimeDomainData(samples);
                peak = 0;
                for (const sample of samples) {
                    peak = Math.max(peak, Math.abs(sample));
                    const weighted = weigh(sample);
                    square += alpha * (weighted * weighted - square);
                }
                level = square <= 1e-20 ? 0 : clamp(10 * Math.log10(square) + 110, 0, 140);
                wave[written++ % WAVE] = level;
            }, analyser.fftSize * 1000 / input.sampleRate);
            mic = { stream, input, timer };
            return 1;
        } catch (error) {
            console.error("web-runtime: microphone: " + error.message);
            for (const track of stream?.getTracks() ?? []) track.stop();
            input?.close();
            return 0;
        }
    }

    function silence() {
        level = peak = written = 0;
        wave.fill(0);
    }

    // 16-bit mono PCM, the file the native hosts write.
    function wav(samples, rate) {
        const view = new DataView(new ArrayBuffer(44 + samples.length * 2));
        const text = (at, value) => [...value].forEach((c, i) => view.setUint8(at + i, c.charCodeAt(0)));
        text(0, "RIFF");
        view.setUint32(4, 36 + samples.length * 2, true);
        text(8, "WAVEfmt ");
        for (const [at, value] of [[16, 16], [24, rate], [28, rate * 2], [40, samples.length * 2]]) view.setUint32(at, value, true);
        for (const [at, value] of [[20, 1], [22, 1], [32, 2], [34, 16]]) view.setUint16(at, value, true);
        text(36, "data");
        samples.forEach((sample, i) => view.setInt16(44 + i * 2, clamp(sample, -1, 1) * 32767, true));
        return new Uint8Array(view.buffer);
    }

    let take;
    async function finishTake(name) {
        const { recorder, chunks } = take;
        take = null;
        await new Promise(resolve => { recorder.onstop = resolve; recorder.stop(); });
        try {
            const decoded = await mic.input.decodeAudioData(await new Blob(chunks).arrayBuffer());
            recorded = wav(decoded.getChannelData(0), decoded.sampleRate);
            return name;
        } catch (error) {
            console.error("web-runtime: recording: " + error.message);
            return "";
        }
    }

    // A reply the guest has to wait for; `failed` is what native returns.
    function later(promise, failed) {
        result = null;
        promise.then(value => result = String(value), error => {
            console.error("web-runtime: audio: " + error.message);
            result = String(failed);
        });
    }

    const calls = {
        wait: () => result === null ? "" : "=" + result,
        load: (path, bus) => later(load(path, +bus), 0),
        unload(sound) {
            stop(+sound, 0);
            if (soundOf(+sound)) sounds[sound - SOUND] = null;
        },
        loaded: sound => +!!soundOf(+sound),
        play(sound, volume, loop, rate, pan, fadeMs) {
            const entry = soundOf(+sound);
            if (!entry) return 0;
            const target = +volume >= 0 ? clamp(+volume, 0, 1) : entry.volume;
            const voice = {
                sound: +sound, bus: entry.bus, buffer: entry.buffer, loop: +loop !== 0, offset: 0,
                rate: clamp(+rate, 0.25, 4), paused: false, gain: graph().createGain(), pan: context.createStereoPanner(),
            };
            voice.pan.pan.value = clamp(+pan, -1, 1);
            voice.pan.connect(voice.gain);
            voice.gain.connect(busOf(entry.bus)?.node ?? master);
            voice.gain.gain.value = +fadeMs > 0 ? 0 : target;
            const handle = VOICE + insert(voices, voice);
            begin(voice);
            if (+fadeMs > 0) ramp(voice.gain.gain, target, +fadeMs);
            return handle;
        },
        stop: (handle, ms) => stop(+handle, +ms),
        pause(handle) {
            const voice = voiceOf(+handle);
            if (!voice || voice.paused) return;
            voice.offset = position(voice);
            voice.paused = true;
            halt(voice);
        },
        resume(handle) {
            const voice = voiceOf(+handle);
            if (!voice?.paused) return;
            voice.paused = false;
            begin(voice);
        },
        volume: (handle, value, ms) => fade(+handle, +value, +ms),
        rate(handle, value) {
            const voice = voiceOf(+handle);
            if (!voice) return;
            voice.offset = position(voice);
            voice.since = context.currentTime;
            voice.rate = clamp(+value, 0.25, 4);
            if (voice.source) voice.source.playbackRate.value = voice.rate;
        },
        pan(handle, value) {
            const voice = voiceOf(+handle);
            if (voice) voice.pan.pan.value = clamp(+value, -1, 1);
        },
        fadeIn: (handle, ms, volume) => fade(+handle, +volume, +ms),
        fadeOut: (handle, ms) => +ms > 0 ? fade(+handle, 0, +ms, true)
            : voiceOf(+handle) ? release(handle - VOICE) : fade(+handle, 0, 0),
        createBus(parent) {
            if (+parent !== 0 && !busOf(+parent)) return 0;
            const node = graph().createGain();
            node.connect(busOf(+parent)?.node ?? master);
            const handle = BUS + insert(buses, { node, parent: +parent, volume: 1, muted: false, soloed: false });
            mix();
            return handle;
        },
        destroyBus(handle) {
            const bus = busOf(+handle);
            if (!bus) return;
            // What played through it plays through the master.
            for (const voice of voices) {
                if (voice?.bus !== +handle) continue;
                voice.gain.disconnect();
                voice.gain.connect(master);
                voice.bus = 0;
            }
            for (const sound of sounds) if (sound?.bus === +handle) sound.bus = 0;
            for (const child of buses) {
                if (child?.parent !== +handle) continue;
                child.node.disconnect();
                child.node.connect(master);
                child.parent = 0;
            }
            bus.node.disconnect();
            buses[handle - BUS] = null;
            mix();
        },
        muteBus(handle, muted) {
            const bus = busOf(+handle);
            if (bus) { bus.muted = +muted !== 0; mix(); }
        },
        soloBus(handle, soloed) {
            const bus = busOf(+handle);
            if (bus) { bus.soloed = +soloed !== 0; mix(); }
        },
        suspend() { suspended = true; context?.suspend(); },
        resumeAll() { suspended = false; context?.resume(); },
        isPlaying(handle) {
            if (voiceOf(+handle)) return +!voiceOf(+handle).paused;
            return +voices.some(voice => voice && voice.sound === +handle && !voice.paused);
        },
        duration: sound => soundOf(+sound)?.buffer.duration ?? 0,
        position: handle => voiceOf(+handle) ? position(voiceOf(+handle)) : 0,
        onEnded(handle, listener) {
            const voice = voiceOf(+handle);
            if (!voice) return 0;
            voice.listener = +listener;
            return voice.serial ??= ++serial;
        },

        createPlayer(url) {
            const element = new Audio(url);
            element.preload = "auto";
            polling ??= setInterval(poll, 100);
            return 1 + insert(players, { element, state: "loading", started: false });
        },
        media(method, handle, ...args) {
            const player = players[handle - 1];
            if (!player) return method === "state" ? "idle" : 0;
            return media[method](player, ...args);
        },

        micStart: () => later(record(), 0),
        micStop() {
            if (!mic) return silence();
            clearInterval(mic.timer);
            for (const track of mic.stream.getTracks()) track.stop();
            mic.input.close();
            mic = take = null;
            silence();
        },
        level: () => level,
        peak: () => peak,
        waveform(count) {
            const n = Math.min(Math.max(0, Math.trunc(+count) || 0), WAVE);
            return Array.from({ length: n }, (_, i) => wave[(written % WAVE + WAVE - n + i) % WAVE]).join(" ");
        },
        outputFile: name => { filename = name; },
        recordStart() {
            if (!mic || take) return;
            // With no take, stopping writes nothing, as on a native host that captured no samples.
            if (!globalThis.MediaRecorder) return console.error("web-runtime: recording: MediaRecorder is unavailable");
            const recorder = new MediaRecorder(mic.stream), chunks = [];
            recorder.ondataavailable = event => chunks.push(event.data);
            recorder.start();
            take = { recorder, chunks };
        },
        recordStop() {
            // As native, a stop consumes the filename. Without one the take still ends.
            const name = filename;
            filename = "";
            later(take ? finishTake(name) : Promise.resolve(""), "");
        },
    };

    return {
        ask(fields) {
            const [method, ...args] = fields.split("\0");
            return String(calls[method]?.(...args) ?? "");
        },
        recorded: () => recorded,
    };
}
