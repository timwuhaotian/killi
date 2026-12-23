#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <libproc.h>
#import <unistd.h>

extern BOOL KilWindow(pid_t *, CGWindowID *, CGRect *);
extern NSData *KilCapture(CGWindowID, pid_t, CGRect, NSString **);
extern BOOL KilInput(NSDictionary *, pid_t, CGWindowID, CGRect, NSString **);
extern bool KilCancelled(const void *);
extern void KilResult(void *, const void *, size_t, const char *);

typedef struct {
    pid_t pid;
    CGWindowID id;
    CGRect frame;
} Window;

static _Thread_local const void *cancel;
static _Thread_local BOOL stopped;

BOOL KilStopped(void) {
    stopped = stopped || KilCancelled(cancel) || CGEventSourceKeyState(kCGEventSourceStateHIDSystemState, 53);
    return stopped;
}

static pid_t KilFront(void) {
    Window window;
    return KilWindow(&window.pid, &window.id, &window.frame) ? window.pid : 0;
}

static pid_t appOf(pid_t pid) {
    char path[PROC_PIDPATHINFO_MAXSIZE];
    if (proc_pidpath(pid, path, sizeof path) <= 0) return 0;
    for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
        if (app.activationPolicy != NSApplicationActivationPolicyRegular) continue;
        NSString *bundle = app.bundleURL.URLByResolvingSymlinksInPath.path;
        if (app.processIdentifier == pid || (bundle && [@(path) hasPrefix:[bundle stringByAppendingString:@"/"]]))
            return app.processIdentifier;
    }
    return 0;
}

pid_t KilHost(void) {
    @autoreleasepool {
        struct proc_bsdinfo info;
        pid_t pid = getppid();
        while (pid > 1) {
            pid_t app = appOf(pid);
            if (app) return app;
            if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof info) != sizeof info) break;
            pid = info.pbi_ppid;
        }
        return KilFront();
    }
}

int KilAccess(void) {
    if (@available(macOS 14.0, *)) {} else return 0;
    BOOL screen = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess();
    BOOL input = AXIsProcessTrustedWithOptions(
        (__bridge CFDictionaryRef)@{(__bridge id)kAXTrustedCheckOptionPrompt: @YES});
    return (screen ? 0 : 1) | (input ? 0 : 2);
}

static BOOL named(pid_t pid, NSString *name) {
    NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
    NSString *file = app.bundleURL.lastPathComponent.stringByDeletingPathExtension;
    return [app.localizedName caseInsensitiveCompare:name] == NSOrderedSame ||
        [file caseInsensitiveCompare:name] == NSOrderedSame;
}

static NSString *openApp(NSString *name) API_AVAILABLE(macos(14.0)) {
    if (![name isKindOfClass:NSString.class] || !name.length || name.length > 128 || [name containsString:@"/"])
        return @"Give `app`, the app's name, such as Safari.";
    pid_t before = KilFront();
    NSTask *task = [NSTask new];
    task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/open"];
    task.arguments = @[@"-a", name];
    task.standardInput = task.standardOutput = task.standardError = NSFileHandle.fileHandleWithNullDevice;
    if (![task launchAndReturnError:NULL]) return @"Cannot open apps.";
    [task waitUntilExit];
    if (task.terminationStatus) return @"No app has that name.";
    double end = NSProcessInfo.processInfo.systemUptime + 5;
    while (!KilStopped() && NSProcessInfo.processInfo.systemUptime < end) {
        pid_t front = KilFront();
        if (front && (front != before || named(front, name))) break;
        usleep(50000);
    }
    return nil;
}

static NSString *perform(NSData *data, pid_t host, Window *window, void *out) API_AVAILABLE(macos(14.0)) {
    NSDictionary *args = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
    BOOL open = [args[@"action"] isEqual:@"open"];
    BOOL input = !open && ![args[@"action"] isEqual:@"screenshot"];
    NSString *error = nil;
    if (KilStopped()) return @"Cancelled";
    if (!CGPreflightScreenCaptureAccess()) return @"Enable Screen Recording for your terminal and restart it.";
    if (input && !AXIsProcessTrusted()) return @"Enable Accessibility for your terminal and restart it.";
    if (open && (error = openApp(args[@"app"]))) return error;
    if (KilStopped()) return @"Cancelled";
    Window current;
    if (!KilWindow(&current.pid, &current.id, &current.frame)) return @"No app window is in front. Open an app first.";
    if (current.pid == host)
        return @"The terminal running killi is in front, and it is off limits. Open another app first.";
    if (input && (current.pid != window->pid || current.id != window->id || !CGRectEqualToRect(current.frame, window->frame)))
        return @"Window changed. Request a new screenshot.";
    if (input && !KilInput(args, current.pid, current.id, current.frame, &error)) return error ?: @"Input failed";
    if (input || open) usleep(150000);
    if (KilStopped()) return @"Cancelled; input may have occurred.";
    if (!KilWindow(&window->pid, &window->id, &window->frame) || window->pid == host)
        return @"Window changed. Input may have occurred; inspect before retrying.";
    NSData *image = KilCapture(window->id, window->pid, window->frame, &error);
    if (KilStopped()) return @"Cancelled; input may have occurred.";
    if (!image) return input ? @"Input sent but capture failed. Inspect before retrying." : error ?: @"Capture failed";
    KilResult(out, image.bytes, image.length, NULL);
    return nil;
}

void KilRun(const void *json, size_t len, pid_t host, Window *window, const void *flag, void *out) {
    @autoreleasepool {
        cancel = flag;
        stopped = NO;
        NSString *error = @"Skydive requires macOS 14 or later.";
        @try {
            if (@available(macOS 14.0, *)) {
                error = perform([NSData dataWithBytes:json length:len], host, window, out);
            }
        } @catch (NSException *exception) {
            error = @"Skydive failed. Inspect before retrying.";
        }
        cancel = NULL;
        if (error) KilResult(out, NULL, 0, error.UTF8String);
    }
}
