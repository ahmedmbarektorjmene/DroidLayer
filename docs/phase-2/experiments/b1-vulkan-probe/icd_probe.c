#include <dlfcn.h>
#include <stdio.h>
#include <string.h>
#include <vulkan/vulkan.h>

typedef VkResult (*PFN_vk_icdNegotiate)(uint32_t *);
typedef PFN_vkGetInstanceProcAddr (*PFN_vk_icdGIPA)(VkInstance);

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    setvbuf(stderr, NULL, _IONBF, 0);
    fprintf(stderr, "icd probe: start\n");
    fprintf(stderr, "icd probe: before dlopen\n");
    void *so = dlopen("/system/lib64/hw/vulkan.pastel.so", RTLD_NOW | RTLD_LOCAL);
    printf("dlopen(vulkan.pastel.so) -> %p\n", so);
    if (!so) {
        printf("dlerror=%s\n", dlerror());
        return 1;
    }
    fprintf(stderr, "icd probe: after dlopen\n");
    void *hmi = dlsym(so, "HMI");
    printf("dlsym(HMI) -> %p\n", hmi);
    if (hmi) {
        printf("HMI tag=0x%08x\n", *(const unsigned int *)hmi);
    }
    PFN_vk_icdNegotiate neg = (PFN_vk_icdNegotiate)dlsym(so, "vk_icdNegotiateLoaderICDInterfaceVersion");
    if (neg) {
        uint32_t ver = 7;
        VkResult r = neg(&ver);
        printf("negotiate -> %d version=%u\n", r, ver);
    }
    PFN_vkGetInstanceProcAddr gipa =
        (PFN_vkGetInstanceProcAddr)dlsym(so, "vk_icdGetInstanceProcAddr");
    printf("vk_icdGetInstanceProcAddr -> %p\n", (void *)gipa);
    if (!gipa) return 2;
    PFN_vkCreateInstance create = (PFN_vkCreateInstance)gipa(NULL, "vkCreateInstance");
    printf("vkCreateInstance -> %p\n", (void *)create);
    if (!create) return 4;

    VkApplicationInfo app = {0};
    app.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO;
    app.pApplicationName = "andlink-icd-probe";
    app.applicationVersion = 1;
    app.apiVersion = VK_API_VERSION_1_1;

    VkInstanceCreateInfo ci = {0};
    ci.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO;
    ci.pApplicationInfo = &app;
    VkInstance inst = VK_NULL_HANDLE;
    VkResult r = create(&ci, NULL, &inst);
    printf("vkCreateInstance -> %d inst=%p\n", r, (void *)inst);
    if (r != VK_SUCCESS) return 5;

    PFN_vkEnumeratePhysicalDevices epd =
        (PFN_vkEnumeratePhysicalDevices)gipa(inst, "vkEnumeratePhysicalDevices");
    PFN_vkGetPhysicalDeviceProperties gpp =
        (PFN_vkGetPhysicalDeviceProperties)gipa(inst, "vkGetPhysicalDeviceProperties");
    PFN_vkCreateDevice cdev = (PFN_vkCreateDevice)gipa(inst, "vkCreateDevice");
    PFN_vkGetDeviceQueue gdq = (PFN_vkGetDeviceQueue)gipa(inst, "vkGetDeviceQueue");
    PFN_vkDestroyDevice ddev = (PFN_vkDestroyDevice)gipa(inst, "vkDestroyDevice");
    PFN_vkDestroyInstance dinst = (PFN_vkDestroyInstance)gipa(inst, "vkDestroyInstance");
    uint32_t count = 0;
    r = epd(inst, &count, NULL);
    printf("vkEnumeratePhysicalDevices(count) -> %d count=%u\n", r, count);
    if (r == VK_SUCCESS && count > 0) {
        VkPhysicalDevice devs[8];
        if (count > 8) count = 8;
        r = epd(inst, &count, devs);
        printf("vkEnumeratePhysicalDevices(list) -> %d count=%u\n", r, count);
        for (uint32_t i = 0; i < count; i++) {
            VkPhysicalDeviceProperties p;
            memset(&p, 0, sizeof(p));
            gpp(devs[i], &p);
            printf("device[%u]: name='%s' type=%u api=%u.%u.%u vendor=0x%x device=0x%x\n",
                   i, p.deviceName, p.deviceType, VK_VERSION_MAJOR(p.apiVersion),
                   VK_VERSION_MINOR(p.apiVersion), VK_VERSION_PATCH(p.apiVersion),
                   p.vendorID, p.deviceID);
        }
        if (cdev) {
            float prio = 1.0f;
            VkDeviceQueueCreateInfo qci = {0};
            qci.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO;
            qci.queueFamilyIndex = 0;
            qci.queueCount = 1;
            qci.pQueuePriorities = &prio;
            VkDeviceCreateInfo dci = {0};
            dci.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO;
            dci.queueCreateInfoCount = 1;
            dci.pQueueCreateInfos = &qci;
            VkDevice dev = VK_NULL_HANDLE;
            r = cdev(devs[0], &dci, NULL, &dev);
            printf("vkCreateDevice -> %d dev=%p\n", r, (void *)dev);
            if (r == VK_SUCCESS) {
                VkQueue q = VK_NULL_HANDLE;
                if (gdq) gdq(dev, 0, 0, &q);
                printf("vkGetDeviceQueue -> %p\n", (void *)q);
                if (ddev) ddev(dev, NULL);
            }
        }
    }
    if (dinst) dinst(inst, NULL);
    printf("ICD_PROBE_DONE\n");
    return 0;
}
