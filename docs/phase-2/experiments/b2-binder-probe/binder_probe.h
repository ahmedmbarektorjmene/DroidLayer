// Shared transaction codes and descriptors for the B2/B3 Binder probe.
#pragma once
#include <cstdint>

namespace andlink_probe {
static constexpr uint32_t kTxnPing = 1;
static constexpr uint32_t kTxnEchoString = 2;
static constexpr uint32_t kTxnWho = 3;
static constexpr uint32_t kTxnFdEcho = 4;
static constexpr const char* kDescriptor = "andlink.test.IProbe";
static constexpr const char* kEchoService = "andlink.test.Echo";
static constexpr const char* kDieService = "andlink.test.Die";
}  // namespace andlink_probe
