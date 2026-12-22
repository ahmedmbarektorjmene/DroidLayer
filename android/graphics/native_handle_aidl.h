// Local reimplementation of AOSP's NativeHandle <-> native_handle_t conversion
// semantics (frameworks/native/libs/nativewindow/AIDLNativeWindow? actually
// hardware/interfaces/common/support/NativeHandle.cpp) for the host-backed HAL.
#pragma once

#include <aidl/android/hardware/common/NativeHandle.h>
#include <cutils/native_handle.h>
#include <fcntl.h>
#include <cstdint>
#include <cstring>
#include <vector>

namespace droidlinux::graphics {

inline bool isAidlNativeHandleEmpty(
        const aidl::android::hardware::common::NativeHandle& handle) {
    return handle.fds.empty() && handle.ints.empty();
}

inline native_handle_t* fromAidl(const aidl::android::hardware::common::NativeHandle& handle,
                                 bool doDup) {
    if (handle.fds.size() > static_cast<size_t>(INT32_MAX) ||
        handle.ints.size() > static_cast<size_t>(INT32_MAX)) {
        return nullptr;
    }
    native_handle_t* to = native_handle_create(static_cast<int>(handle.fds.size()),
                                               static_cast<int>(handle.ints.size()));
    if (!to) return nullptr;
    for (size_t i = 0; i < handle.fds.size(); i++) {
        int fd = handle.fds[i].get();
        to->data[i] = doDup ? fcntl(fd, F_DUPFD_CLOEXEC, 0) : fd;
    }
    if (!handle.ints.empty()) {
        memcpy(to->data + handle.fds.size(), handle.ints.data(),
               handle.ints.size() * sizeof(int32_t));
    }
    return to;
}

inline native_handle_t* makeFromAidl(
        const aidl::android::hardware::common::NativeHandle& handle) {
    return fromAidl(handle, false);
}

inline native_handle_t* dupFromAidl(
        const aidl::android::hardware::common::NativeHandle& handle) {
    return fromAidl(handle, true);
}

inline aidl::android::hardware::common::NativeHandle toAidl(const native_handle_t* handle,
                                                           bool doDup) {
    aidl::android::hardware::common::NativeHandle to;
    if (!handle) return to;
    to.fds.resize(handle->numFds);
    for (int i = 0; i < handle->numFds; i++) {
        int fd = handle->data[i];
        to.fds[i].set(doDup ? fcntl(fd, F_DUPFD_CLOEXEC, 0) : fd);
    }
    to.ints.assign(handle->data + handle->numFds,
                   handle->data + handle->numFds + handle->numInts);
    return to;
}

inline aidl::android::hardware::common::NativeHandle makeToAidl(
        const native_handle_t* handle) {
    return toAidl(handle, false);
}

inline aidl::android::hardware::common::NativeHandle dupToAidl(
        const native_handle_t* handle) {
    return toAidl(handle, true);
}

}  // namespace droidlinux::graphics
