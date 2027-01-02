/* Shared-memory ring transport between the guest Android audio HAL and the
 * host PipeWire bridge. Both processes map the same memfd; PCM stays in the
 * shared pages and is never copied through the Unix control socket. */
#ifndef DROIDLAYER_AUDIO_RING_H
#define DROIDLAYER_AUDIO_RING_H

#include <stdint.h>

#define DL_AUDIO_MAGIC 0x444c4155u /* "DLAU" */
#define DL_AUDIO_PROTO_VERSION 2u
#define DL_AUDIO_HEADER_SIZE 4096u
#define DL_AUDIO_RING_CAPACITY (256u * 1024u)
#define DL_AUDIO_FRAME_BYTES 4u /* S16_LE stereo */
#define DL_AUDIO_SAMPLE_RATE 48000u
#define DL_AUDIO_CHANNELS 2u
#define DL_AUDIO_SOCKET "/dev/socket/droidlayer_audio"
#define DL_AUDIO_IDLE_NS (600ull * 1000000ull)

enum dl_stream_kind {
    DL_KIND_OUTPUT = 0, /* Android playback -> host PipeWire playback */
    DL_KIND_INPUT = 1,  /* host PipeWire capture -> Android microphone */
};

struct dl_ring_header {
    uint32_t magic;
    uint32_t kind;
    uint32_t capacity;
    uint32_t frame_bytes;
    uint32_t sample_rate;
    uint32_t channels;
    uint32_t write_pos;
    uint32_t read_pos;
    uint32_t closed;
    uint32_t reserved0;
    /* CLOCK_MONOTONIC timestamp (ns) of the last moment the Android side was
     * actually producing (output) or consuming (input) audio. The host bridge
     * publishes the PipeWire node only while this timestamp is recent. */
    uint64_t last_active_ns;
    uint32_t reserved[3];
};

struct dl_open_request {
    uint32_t magic;
    uint32_t version;
    uint32_t kind;
    uint32_t devices;
    uint32_t flags;
    uint32_t sample_rate;
    uint32_t channel_mask;
    uint32_t format;
    char address[128];
};

struct dl_open_response {
    uint32_t magic;
    int32_t status;
    uint32_t data_offset;
    uint32_t capacity;
    uint32_t sample_rate;
    uint32_t channels;
    uint32_t frame_bytes;
    uint32_t reserved;
};

#endif
