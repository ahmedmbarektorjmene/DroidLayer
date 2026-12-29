/*
 * Native host-to-guest input bridge for Android-Linux.
 *
 * The host Wayland presenter translates native Wayland pointer/keyboard
 * events and sends compact text commands over a shared Unix socket. This
 * native process reads those commands, serializes genuine Android
 * KeyEvent/MotionEvent Parcels directly, and injects them through the real
 * IInputManager Binder service with asynchronous mode 0. No Java runtime,
 * ART, JNI, GC or JIT is involved; input still travels through the genuine
 * InputManagerService/InputDispatcher/WindowManager path.
 */
#define _GNU_SOURCE
#include <android/binder_ibinder.h>
#include <android/binder_parcel.h>
#include <android/binder_status.h>

#include <errno.h>
#include <math.h>
#include <poll.h>
#include <signal.h>
#include <sys/stat.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

/* LLNDK platform API exported by libbinder_ndk.so. */
extern AIBinder* AServiceManager_waitForService(const char* instance);

#define DEFAULT_SOCKET_PATH "/data/.droidlinux-wm/input.sock"
#define INPUT_SERVICE_NAME "input"
#define INPUT_INTERFACE_DESCRIPTOR "android.hardware.input.IInputManager"
#define TRANSACTION_INJECT_INPUT_EVENT_TO_TARGET 0x0f
#define INJECT_MODE_ASYNC 0

#define ACTION_KEY_DOWN 0
#define ACTION_MOTION_DOWN 0
#define ACTION_MOTION_UP 1
#define ACTION_MOTION_CANCEL 3
#define SOURCE_MOUSE 8194
#define SOURCE_KEYBOARD 257
#define KEY_DEVICE_VIRTUAL_KEYBOARD -1
#define TOOL_TYPE_MOUSE 3

#define MAX_KEYCODES 1024
#define MAX_LINE 8192

static AIBinder_Class* g_input_class;
static AIBinder* g_input;
static int32_t g_next_event_id = 1;
static int64_t g_key_down_time[MAX_KEYCODES];
static int64_t g_pointer_down_time;
static bool g_logged_connect_attempt;
static int g_inject_failures;

static int64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (int64_t)ts.tv_sec * 1000000000LL + (int64_t)ts.tv_nsec;
}

static void bridge_log(const char* message) {
    fprintf(stdout, "droidlinux-input: %s\n", message);
    fflush(stdout);
}

static void bridge_log_inject_failure(binder_status_t status, int32_t exception) {
    if (g_inject_failures >= 5) {
        return;
    }
    g_inject_failures++;
    fprintf(stdout, "droidlinux-input: inject failed status=%d exception=%d\n",
            (int)status, (int)exception);
    fflush(stdout);
}

static void* input_binder_on_create(void* args) {
    (void)args;
    return NULL;
}

static void input_binder_on_destroy(void* user_data) {
    (void)user_data;
}

static binder_status_t input_binder_on_transact(AIBinder* binder, transaction_code_t code,
                                                const AParcel* in, AParcel* out) {
    (void)binder;
    (void)code;
    (void)in;
    (void)out;
    return STATUS_UNKNOWN_TRANSACTION;
}

static bool ensure_input_service(void) {
    if (g_input != NULL) {
        return true;
    }
    if (g_input_class == NULL) {
        g_input_class = AIBinder_Class_define(INPUT_INTERFACE_DESCRIPTOR,
                                              input_binder_on_create,
                                              input_binder_on_destroy,
                                              input_binder_on_transact);
        if (g_input_class == NULL) {
            bridge_log("unable to define IInputManager binder class");
            return false;
        }
    }
    if (!g_logged_connect_attempt) {
        bridge_log("waiting for input service");
        g_logged_connect_attempt = true;
    }
    AIBinder* binder = AServiceManager_waitForService(INPUT_SERVICE_NAME);
    if (binder == NULL) {
        return false;
    }
    if (!AIBinder_associateClass(binder, g_input_class)) {
        bridge_log("input service descriptor mismatch");
        AIBinder_decStrong(binder);
        return false;
    }
    g_input = binder;
    bridge_log("connected to IInputManager");
    return true;
}

static void drop_input_service(void) {
    if (g_input != NULL) {
        AIBinder_decStrong(g_input);
        g_input = NULL;
    }
}

static inline void write_i32(AParcel* parcel, int32_t value) {
    AParcel_writeInt32(parcel, value);
}

static inline void write_u32(AParcel* parcel, uint32_t value) {
    AParcel_writeUint32(parcel, value);
}

static inline void write_i64(AParcel* parcel, int64_t value) {
    AParcel_writeInt64(parcel, value);
}

static inline void write_f32(AParcel* parcel, float value) {
    AParcel_writeFloat(parcel, value);
}

static inline void write_transform_identity(AParcel* parcel) {
    write_f32(parcel, 1.0f);
    write_f32(parcel, 0.0f);
    write_f32(parcel, 0.0f);
    write_f32(parcel, 0.0f);
    write_f32(parcel, 1.0f);
    write_f32(parcel, 0.0f);
}

static bool transact_inject(AParcel* in) {
    if (g_input == NULL) {
        AParcel_delete(in);
        return false;
    }
    write_i32(in, INJECT_MODE_ASYNC);
    write_i32(in, -1);

    AParcel* out = NULL;
    binder_status_t status =
            AIBinder_transact(g_input, TRANSACTION_INJECT_INPUT_EVENT_TO_TARGET, &in, &out, 0);
    if (in != NULL) {
        /* AIBinder_transact normally consumes input; be defensive on errors. */
        AParcel_delete(in);
    }
    if (status != STATUS_OK) {
        if (out != NULL) {
            AParcel_delete(out);
        }
        /* Any transport error leaves the proxy unusable; reconnect lazily. */
        drop_input_service();
        bridge_log_inject_failure(status, 0);
        return false;
    }
    int32_t exception = 0;
    binder_status_t read_status = AParcel_readInt32(out, &exception);
    bool result = false;
    if (read_status == STATUS_OK && exception == 0) {
        read_status = AParcel_readBool(out, &result);
    }
    AParcel_delete(out);
    if (read_status != STATUS_OK || exception != 0) {
        bridge_log_inject_failure(read_status, exception);
        return false;
    }
    if (!result) {
        bridge_log_inject_failure(STATUS_OK, 0);
    }
    return result;
}

static bool inject_key_event(int32_t display_id, int32_t action, int32_t code,
                             int32_t meta, int32_t repeat, int64_t down_time,
                             int64_t event_time, const char* text, int32_t text_len) {
    if (!ensure_input_service()) {
        return false;
    }
    AParcel* in = NULL;
    binder_status_t status = AIBinder_prepareTransaction(g_input, &in);
    if (status != STATUS_OK) {
        bridge_log_inject_failure(status, 0);
        return false;
    }

    write_i32(in, 1); /* Parcel.writeTypedObject non-null */
    write_i32(in, 2); /* InputEvent.PARCEL_TOKEN_KEY_EVENT */
    write_i32(in, g_next_event_id++);
    write_i32(in, KEY_DEVICE_VIRTUAL_KEYBOARD);
    write_i32(in, SOURCE_KEYBOARD);
    write_i32(in, display_id); /* displayId */
    write_i32(in, -1); /* mHmac == null (writeByteArray) */
    write_i32(in, action);
    write_i32(in, code);
    write_i32(in, repeat);
    write_i32(in, meta);
    write_i32(in, 0); /* scanCode */
    write_i32(in, 0); /* flags */
    write_i64(in, down_time);
    write_i64(in, event_time);
    if (text != NULL) {
        AParcel_writeString(in, text, text_len);
    } else {
        AParcel_writeString(in, NULL, -1);
    }
    return transact_inject(in);
}

static bool inject_motion_event(int32_t display_id, int32_t action, float x, float y,
                                int32_t meta, int32_t buttons, int32_t action_button,
                                int32_t source, float hscroll, float vscroll,
                                int64_t down_time, int64_t event_time) {
    if (!ensure_input_service()) {
        return false;
    }
    AParcel* in = NULL;
    binder_status_t status = AIBinder_prepareTransaction(g_input, &in);
    if (status != STATUS_OK) {
        bridge_log_inject_failure(status, 0);
        return false;
    }

    uint64_t bits = 0;
    float values[5];
    uint32_t value_count = 0;
    const uint64_t axis0 = 0x8000000000000000ULL;
    if (x != 0.0f) {
        bits |= axis0 >> 0;
        values[value_count++] = x;
    }
    if (y != 0.0f) {
        bits |= axis0 >> 1;
        values[value_count++] = y;
    }
    const float pressure = buttons != 0 ? 1.0f : 0.0f;
    if (pressure != 0.0f) {
        bits |= axis0 >> 2;
        values[value_count++] = pressure;
    }
    if (vscroll != 0.0f) {
        bits |= axis0 >> 9;
        values[value_count++] = vscroll;
    }
    if (hscroll != 0.0f) {
        bits |= axis0 >> 10;
        values[value_count++] = hscroll;
    }

    const bool is_mouse_cursor = source == SOURCE_MOUSE;
    const float raw_cursor_x = is_mouse_cursor ? x : NAN;
    const float raw_cursor_y = is_mouse_cursor ? y : NAN;

    write_i32(in, 1); /* Parcel.writeTypedObject non-null */
    write_i32(in, 1); /* InputEvent.PARCEL_TOKEN_MOTION_EVENT */
    /* MotionEvent::writeToParcel */
    write_i32(in, 1); /* pointerCount */
    write_i32(in, 1); /* sampleCount */
    write_i32(in, g_next_event_id++);
    write_i32(in, 0); /* deviceId */
    write_u32(in, (uint32_t)source);
    write_i32(in, display_id); /* displayId */
    const int8_t hmac[32] = {0};
    AParcel_writeByteArray(in, hmac, (int32_t)sizeof(hmac));
    write_i32(in, action);
    write_i32(in, action_button);
    write_u32(in, action == ACTION_MOTION_CANCEL ? 32u : 0u); /* flags */
    write_i32(in, 0); /* edgeFlags */
    write_i32(in, meta);
    write_i32(in, buttons);
    AParcel_writeByte(in, 0); /* classification = NONE */
    write_transform_identity(in); /* transform */
    write_f32(in, 1.0f); /* xPrecision */
    write_f32(in, 1.0f); /* yPrecision */
    write_f32(in, raw_cursor_x);
    write_f32(in, raw_cursor_y);
    write_transform_identity(in); /* rawTransform */
    write_i64(in, down_time);
    write_i32(in, 0); /* pointerProperties[0].id */
    write_i32(in, TOOL_TYPE_MOUSE); /* pointerProperties[0].toolType */
    write_i64(in, event_time); /* sampleEventTimes[0] */
    write_i64(in, (int64_t)bits);
    for (uint32_t i = 0; i < value_count; i++) {
        write_f32(in, values[i]);
    }
    AParcel_writeBool(in, false); /* isResampled */
    return transact_inject(in);
}

static int base64_value(unsigned char c) {
    if (c >= 'A' && c <= 'Z') {
        return (int)(c - 'A');
    }
    if (c >= 'a' && c <= 'z') {
        return (int)(c - 'a') + 26;
    }
    if (c >= '0' && c <= '9') {
        return (int)(c - '0') + 52;
    }
    if (c == '+') {
        return 62;
    }
    if (c == '/') {
        return 63;
    }
    return -1;
}

static int32_t decode_base64(const char* input, char* output, int32_t output_capacity) {
    uint32_t accumulator = 0;
    int bits = 0;
    int32_t written = 0;
    for (const unsigned char* p = (const unsigned char*)input; *p != '\0'; p++) {
        if (*p == '=') {
            break;
        }
        const int value = base64_value(*p);
        if (value < 0) {
            continue;
        }
        accumulator = (accumulator << 6) | (uint32_t)value;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            if (written < output_capacity) {
                output[written++] = (char)((accumulator >> bits) & 0xffu);
            }
        }
    }
    return written;
}

static int split_fields(char* line, char** fields, int max_fields) {
    int count = 0;
    char* p = line;
    while (*p != '\0' && count < max_fields) {
        while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') {
            p++;
        }
        if (*p == '\0') {
            break;
        }
        fields[count++] = p;
        while (*p != '\0' && *p != ' ' && *p != '\t' && *p != '\r' && *p != '\n') {
            p++;
        }
        if (*p != '\0') {
            *p++ = '\0';
        }
    }
    return count;
}

static int32_t parse_i32(const char* text) {
    return (int32_t)strtol(text, NULL, 10);
}

static float parse_f32(const char* text) {
    return strtof(text, NULL);
}

static void handle_key(int32_t display_id, char** fields, int count) {
    if (count < 5) {
        return;
    }
    const int32_t action = parse_i32(fields[1]);
    const int32_t code = parse_i32(fields[2]);
    const int32_t meta = parse_i32(fields[3]);
    const int32_t repeat = parse_i32(fields[4]);
    const int64_t now = now_ns();
    int64_t down_time = now;
    const bool tracked = code >= 0 && code < MAX_KEYCODES;
    if (action == ACTION_KEY_DOWN) {
        if (repeat == 0 || (tracked && g_key_down_time[code] == 0)) {
            down_time = now;
            if (tracked) {
                g_key_down_time[code] = now;
            }
        } else if (tracked) {
            down_time = g_key_down_time[code];
        }
    } else {
        if (tracked && g_key_down_time[code] != 0) {
            down_time = g_key_down_time[code];
            g_key_down_time[code] = 0;
        }
    }
    inject_key_event(display_id, action, code, meta, repeat, down_time, now, NULL, -1);
}

static void handle_text(int32_t display_id, char** fields, int count) {
    if (count < 2) {
        return;
    }
    static char decoded[MAX_LINE];
    const int32_t length = decode_base64(fields[1], decoded, (int32_t)(sizeof(decoded) - 1));
    if (length <= 0) {
        return;
    }
    decoded[length] = '\0';
    const int64_t now = now_ns();
    inject_key_event(display_id, 2 /* ACTION_MULTIPLE */, 0, 0, 0, now, now, decoded, length);
}

static void handle_motion(int32_t display_id, char** fields, int count) {
    if (count < 10) {
        return;
    }
    const int32_t action = parse_i32(fields[1]);
    const float x = parse_f32(fields[2]);
    const float y = parse_f32(fields[3]);
    const int32_t meta = parse_i32(fields[4]);
    const int32_t buttons = parse_i32(fields[5]);
    const int32_t action_button = parse_i32(fields[6]);
    const int32_t source = parse_i32(fields[7]);
    const float hscroll = parse_f32(fields[8]);
    const float vscroll = parse_f32(fields[9]);
    const int64_t now = now_ns();
    if (action == ACTION_MOTION_DOWN || g_pointer_down_time == 0) {
        g_pointer_down_time = now;
    }
    const int64_t down_time = g_pointer_down_time;
    inject_motion_event(display_id, action, x, y, meta, buttons, action_button, source,
                        hscroll, vscroll, down_time, now);
    if (action == ACTION_MOTION_UP || action == ACTION_MOTION_CANCEL) {
        g_pointer_down_time = 0;
    }
}

static void handle_back(int32_t display_id) {
    const int64_t now = now_ns();
    inject_key_event(display_id, ACTION_KEY_DOWN, 4 /* KEYCODE_BACK */, 0, 0, now, now, NULL, -1);
    inject_key_event(display_id, 1 /* ACTION_KEY_UP */, 4, 0, 0, now, now, NULL, -1);
}

static void handle_line(char* line) {
    char* fields[14];
    const int count = split_fields(line, fields, (int)(sizeof(fields) / sizeof(fields[0])));
    if (count < 2) {
        return;
    }
    const int32_t display_id = parse_i32(fields[0]);
    char** cmd = fields + 1;
    const int cmd_count = count - 1;
    switch (cmd[0][0]) {
        case 'K':
            if (cmd[0][1] == '\0') {
                handle_key(display_id, cmd, cmd_count);
            }
            break;
        case 'T':
            if (cmd[0][1] == '\0') {
                handle_text(display_id, cmd, cmd_count);
            }
            break;
        case 'M':
            if (cmd[0][1] == '\0') {
                handle_motion(display_id, cmd, cmd_count);
            }
            break;
        case 'B':
            if (cmd[0][1] == '\0') {
                handle_back(display_id);
            }
            break;
        default:
            break;
    }
}

#define MAX_CLIENTS 64

struct Client {
    int fd;
    char line[MAX_LINE];
    size_t length;
};

static int open_listener(const char* path) {
    struct sockaddr_un address;
    const size_t path_len = strlen(path);
    if (path_len >= sizeof(address.sun_path)) return -1;
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    if (fd < 0) return -1;
    unlink(path);
    memset(&address, 0, sizeof(address));
    address.sun_family = AF_UNIX;
    memcpy(address.sun_path, path, path_len + 1);
    if (bind(fd, (struct sockaddr*)&address, (socklen_t)sizeof(address)) != 0) {
        close(fd);
        return -1;
    }
    chmod(path, 0666);
    if (listen(fd, 16) != 0) {
        close(fd);
        unlink(path);
        return -1;
    }
    return fd;
}

int main(int argc, char** argv) {
    const char* socket_path = argc > 1 ? argv[1] : DEFAULT_SOCKET_PATH;
    signal(SIGPIPE, SIG_IGN);
    int listen_fd = -1;
    struct Client clients[MAX_CLIENTS];
    for (int i = 0; i < MAX_CLIENTS; i++) {
        clients[i].fd = -1;
        clients[i].length = 0;
    }
    for (;;) {
        if (listen_fd < 0) {
            listen_fd = open_listener(socket_path);
            if (listen_fd < 0) {
                usleep(200000);
                continue;
            }
            char message[256];
            snprintf(message, sizeof(message), "listening on %s", socket_path);
            bridge_log(message);
        }
        struct pollfd pfds[MAX_CLIENTS + 1];
        int pfds_count = 1;
        pfds[0].fd = listen_fd;
        pfds[0].events = POLLIN;
        pfds[0].revents = 0;
        for (int i = 0; i < MAX_CLIENTS; i++) {
            if (clients[i].fd < 0) continue;
            pfds[pfds_count].fd = clients[i].fd;
            pfds[pfds_count].events = POLLIN;
            pfds[pfds_count].revents = 0;
            pfds_count++;
        }
        int pr = poll(pfds, (nfds_t)pfds_count, 500);
        if (pr < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (pr == 0) continue;
        if (pfds[0].revents & POLLIN) {
            for (;;) {
                int cfd = accept4(listen_fd, NULL, NULL, SOCK_CLOEXEC | SOCK_NONBLOCK);
                if (cfd < 0) break;
                bool placed = false;
                for (int i = 0; i < MAX_CLIENTS; i++) {
                    if (clients[i].fd < 0) {
                        clients[i].fd = cfd;
                        clients[i].length = 0;
                        placed = true;
                        break;
                    }
                }
                if (!placed) close(cfd);
            }
        }
        for (int i = 0; i < MAX_CLIENTS; i++) {
            if (clients[i].fd < 0) continue;
            bool found = false;
            for (int j = 1; j < pfds_count; j++) {
                if (pfds[j].fd == clients[i].fd) {
                    found = true;
                    if (!(pfds[j].revents & (POLLIN | POLLERR | POLLHUP))) break;
                    break;
                }
            }
            if (!found) continue;
            char buffer[4096];
            for (;;) {
                const ssize_t received = read(clients[i].fd, buffer, sizeof(buffer));
                if (received < 0) {
                    if (errno == EINTR) continue;
                    break;
                }
                if (received == 0) {
                    close(clients[i].fd);
                    clients[i].fd = -1;
                    clients[i].length = 0;
                    break;
                }
                for (ssize_t k = 0; k < received; k++) {
                    const char c = buffer[k];
                    if (c == '\n') {
                        clients[i].line[clients[i].length] = '\0';
                        if (clients[i].length > 0) handle_line(clients[i].line);
                        clients[i].length = 0;
                    } else if (c != '\r' && clients[i].length + 1 < sizeof(clients[i].line)) {
                        clients[i].line[clients[i].length++] = c;
                    }
                }
            }
        }
    }
    return 0;
}
