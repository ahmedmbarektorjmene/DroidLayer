#include <dlfcn.h>
#include <sys/system_properties.h>
#include <stdio.h>
#include <string.h>
#include <vulkan/vulkan.h>

static void prop(const char *name) {
    char buf[PROP_VALUE_MAX] = {0};
    int n = __system_property_get(name, buf);
    printf("property %s len=%d value='%s'\n", name, n, buf);
}

int main(void) {
    prop("ro.hardware");
    prop("ro.hardware.vulkan");
    prop("ro.board.platform");
    prop("ro.vulkan.apex");
    prop("ro.debuggable");

    void *lib = dlopen("libvulkan.so", RTLD_NOW);
    printf("dlopen(libvulkan.so) -> %p\n", lib);
    if (!lib) {
        printf("dlerror=%s\n", dlerror());
        return 1;
    }
    PFN_vkGetInstanceProcAddr gipa =
        (PFN_vkGetInstanceProcAddr)dlsym(lib, "vkGetInstanceProcAddr");
    printf("vkGetInstanceProcAddr -> %p\n", (void *)gipa);
    if (!gipa) {
        printf("dlerror=%s\n", dlerror());
        return 2;
    }
    PFN_vkEnumerateInstanceExtensionProperties eiep =
        (PFN_vkEnumerateInstanceExtensionProperties)gipa(NULL, "vkEnumerateInstanceExtensionProperties");
    if (eiep) {
        uint32_t n = 0;
        VkResult r = eiep(NULL, &n, NULL);
        printf("vkEnumerateInstanceExtensionProperties(loader) -> %d count=%u\n", r, n);
    }
    PFN_vkEnumerateInstanceVersion eiv =
        (PFN_vkEnumerateInstanceVersion)gipa(NULL, "vkEnumerateInstanceVersion");
    if (eiv) {
        uint32_t v = 0;
        VkResult r = eiv(&v);
        printf("vkEnumerateInstanceVersion -> %d version=%u.%u.%u\n", r,
               VK_VERSION_MAJOR(v), VK_VERSION_MINOR(v), VK_VERSION_PATCH(v));
    }
    PFN_vkCreateInstance create =
        (PFN_vkCreateInstance)gipa(NULL, "vkCreateInstance");
    printf("vkCreateInstance -> %p\n", (void *)create);
    if (!create) return 3;

    VkApplicationInfo app = {0};
    app.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO;
    app.pApplicationName = "andlink-vulkan-probe";
    app.applicationVersion = 1;
    app.apiVersion = VK_API_VERSION_1_1;

    VkInstanceCreateInfo ci = {0};
    ci.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO;
    ci.pApplicationInfo = &app;

    VkInstance inst = VK_NULL_HANDLE;
    VkResult r = create(&ci, NULL, &inst);
    printf("vkCreateInstance -> %d inst=%p\n", r, (void *)inst);
    if (r != VK_SUCCESS) {
        printf("VULKAN_PROBE_FAILED create=%d\n", r);
        return 4;
    }
    PFN_vkEnumeratePhysicalDevices epd =
        (PFN_vkEnumeratePhysicalDevices)gipa(inst, "vkEnumeratePhysicalDevices");
    uint32_t count = 0;
    r = epd(inst, &count, NULL);
    printf("vkEnumeratePhysicalDevices(count) -> %d count=%u\n", r, count);
    if (count > 0 && count <= 8) {
        VkPhysicalDevice devs[8];
        r = epd(inst, &count, devs);
        printf("vkEnumeratePhysicalDevices(list) -> %d count=%u\n", r, count);
        for (uint32_t i = 0; i < count; i++) {
            VkPhysicalDeviceProperties p;
            PFN_vkGetPhysicalDeviceProperties gpp =
                (PFN_vkGetPhysicalDeviceProperties)gipa(inst, "vkGetPhysicalDeviceProperties");
            gpp(devs[i], &p);
            printf("device[%u]: name='%s' type=%u api=%u.%u.%u vendor=0x%x device=0x%x\n",
                   i, p.deviceName, p.deviceType, VK_VERSION_MAJOR(p.apiVersion),
                   VK_VERSION_MINOR(p.apiVersion), VK_VERSION_PATCH(p.apiVersion),
                   p.vendorID, p.deviceID);
        }
    }
    PFN_vkDestroyInstance destroy =
        (PFN_vkDestroyInstance)gipa(inst, "vkDestroyInstance");
    if (destroy) destroy(inst, NULL);
    printf("VULKAN_PROBE_DONE\n");
    return 0;
}
