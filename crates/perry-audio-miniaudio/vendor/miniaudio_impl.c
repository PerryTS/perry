/* perry-audio-miniaudio — single TU implementation of miniaudio v0.11.22.
 * The header is included once with MINIAUDIO_IMPLEMENTATION; everything
 * else in this crate links against the symbols compiled here.
 */
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"

/* ---- perry helpers: the miniaudio calls whose configs pass by value. ---- */

/* One voice of in-memory PCM: a cursor over frames the caller owns, and the sound that plays
 * it. The sound comes first so a pointer to the voice is a pointer to its ma_sound. */
typedef struct {
    ma_sound sound;
    ma_audio_buffer_ref cursor;
} perry_pcm_voice;

size_t perry_ma_pcm_voice_size(void) { return sizeof(perry_pcm_voice); }

/* `frames` are interleaved f32, `channels` to a frame, and must outlive the voice. */
ma_result perry_ma_pcm_voice_init(ma_engine* engine, const float* frames, ma_uint32 channels,
                                  ma_uint32 sample_rate, ma_uint64 frame_count,
                                  ma_sound_group* group, perry_pcm_voice* voice) {
    ma_result rc = ma_audio_buffer_ref_init(ma_format_f32, channels, frames, frame_count,
                                            &voice->cursor);
    if (rc != MA_SUCCESS) return rc;
    voice->cursor.sampleRate = sample_rate;
    return ma_sound_init_from_data_source(engine, &voice->cursor, 0, group, &voice->sound);
}

size_t perry_ma_lpf_node_size(void) { return sizeof(ma_lpf_node); }

static ma_node* perry_ma_target(ma_engine* engine, ma_sound_group* group) {
    return group != NULL ? (ma_node*)group : ma_engine_get_endpoint(engine);
}

/* Put a 2nd-order (12 dB per octave) low-pass at `cutoff` Hz between `sound` and `group`
 * (the engine's endpoint when NULL). */
ma_result perry_ma_lowpass_insert(ma_engine* engine, ma_sound* sound, ma_sound_group* group,
                                  double cutoff, ma_lpf_node* node) {
    ma_lpf_node_config config = ma_lpf_node_config_init(
        ma_engine_get_channels(engine), ma_engine_get_sample_rate(engine), cutoff, 2);
    ma_result rc = ma_lpf_node_init(ma_engine_get_node_graph(engine), &config, NULL, node);
    if (rc != MA_SUCCESS) return rc;
    rc = ma_node_attach_output_bus(node, 0, perry_ma_target(engine, group), 0);
    if (rc != MA_SUCCESS) return rc;
    return ma_node_attach_output_bus(sound, 0, node, 0);
}

ma_result perry_ma_lowpass_set(ma_engine* engine, ma_lpf_node* node, double cutoff) {
    ma_lpf_config config = ma_lpf_config_init(ma_format_f32, ma_engine_get_channels(engine),
                                              ma_engine_get_sample_rate(engine), cutoff, 2);
    return ma_lpf_node_reinit(&config, node);
}

/* Route `sound` past the filter again, straight to `group`. */
ma_result perry_ma_lowpass_bypass(ma_engine* engine, ma_sound* sound, ma_sound_group* group) {
    return ma_node_attach_output_bus(sound, 0, perry_ma_target(engine, group), 0);
}

/* Route `sound` through the filter again. */
ma_result perry_ma_lowpass_route(ma_sound* sound, ma_lpf_node* node) {
    return ma_node_attach_output_bus(sound, 0, node, 0);
}

void perry_ma_lpf_node_uninit(ma_lpf_node* node) { ma_lpf_node_uninit(node, NULL); }
