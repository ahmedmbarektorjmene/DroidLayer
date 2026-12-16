/* Experiment D only: no-op libprocessgroup shim for kernel without writable Android cgroup layout. */
#define STUB(alias, name, ret) \
    ret name(void) __asm__(alias); \
    __attribute__((visibility("default"))) ret name(void) { return 0; }
#define STUB_TRUE(alias, name) \
    _Bool name(void) __asm__(alias); \
    __attribute__((visibility("default"))) _Bool name(void) { return 1; }

__attribute__((visibility("default"))) int stub_create_process_group(void) __asm__("_Z18createProcessGroupjib");
__attribute__((visibility("default"))) int stub_create_process_group(void) { return 0; }

STUB_TRUE("_Z15SetTaskProfilesiRKNSt3__16vectorINS_12basic_stringIcNS_11char_traitsIcEENS_9allocatorIcEEEENS4_IS6_EEEEb", stub_set_task_profiles_vector)
STUB_TRUE("_Z15SetTaskProfilesiSt16initializer_listINSt3__117basic_string_viewIcNS0_11char_traitsIcEEEEEb", stub_set_task_profiles_init)
STUB_TRUE("_Z15SetTaskProfilesiNSt3__14spanIKNS_17basic_string_viewIcNS_11char_traitsIcEEEELm18446744073709551615EEEb", stub_set_task_profiles_span)
STUB("_Z24sendSignalToProcessGroupjii", stub_send_signal_pg, int)
STUB("_Z27removeAllEmptyProcessGroupsv", stub_remove_empty_pg, int)
STUB("_Z31DropTaskProfilesResourceCachingv", stub_drop_cache, int)
STUB("_ZN24libprocessgroup_platform16killProcessGroupEji", stub_kill_pg, int)
