#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <unistd.h>

extern BOOL KilWindow(NSString *, pid_t *, CGWindowID *, CGRect *);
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

static BOOL approve(NSString *request) {
    NSDictionary *options = @{
        (__bridge id)kCFUserNotificationAlertHeaderKey: @"killi: allow one action and share this window with the model?",
        (__bridge id)kCFUserNotificationAlertMessageKey: request,
        (__bridge id)kCFUserNotificationDefaultButtonTitleKey: @"Deny",
        (__bridge id)kCFUserNotificationAlternateButtonTitleKey: @"Cancel",
        (__bridge id)kCFUserNotificationOtherButtonTitleKey: @"Allow once"
    };
    SInt32 status;
    CFUserNotificationRef alert = CFUserNotificationCreate(NULL, 45, kCFUserNotificationCautionAlertLevel,
        &status, (__bridge CFDictionaryRef)options);
    if (!alert) return NO;
    BOOL approved = NO;
    double end = NSProcessInfo.processInfo.systemUptime + 45;
    while (!status && !KilStopped() && NSProcessInfo.processInfo.systemUptime < end) {
        CFOptionFlags response = 0;
        SInt32 result = CFUserNotificationReceiveResponse(alert, 0.03, &response);
        if (result == kCFMessagePortReceiveTimeout || result == MACH_RCV_TIMED_OUT) continue;
        approved = result == 0 && response == kCFUserNotificationOtherResponse;
        break;
    }
    if (!approved) CFUserNotificationCancel(alert);
    CFRelease(alert);
    return approved;
}

static NSString *perform(NSData *data, Window *window, void *out) API_AVAILABLE(macos(14.0)) {
    NSDictionary *args = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
    NSString *bundle = args[@"app"];
    BOOL input = ![args[@"action"] isEqual:@"screenshot"];
    if (KilStopped()) return @"Cancelled";
    if (!CGPreflightScreenCaptureAccess()) return @"Enable Screen Recording for your terminal and restart it.";
    if (input && !AXIsProcessTrusted()) return @"Enable Accessibility for your terminal and restart it.";
    Window current;
    if (!KilWindow(bundle, &current.pid, &current.id, &current.frame))
        return @"Bring the configured app to the front, then request a screenshot.";
    if (input && (current.pid != window->pid || current.id != window->id || !CGRectEqualToRect(current.frame, window->frame)))
        return @"Window changed. Request a new screenshot.";
    if (!approve([[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding]))
        return @"Not approved. Stop and ask the user before retrying.";
    usleep(150000);
    NSString *error = nil;
    if (KilStopped()) return @"Cancelled";
    if (input) {
        if (!KilInput(args, current.pid, current.id, current.frame, &error)) return error ?: @"Input failed";
        usleep(150000);
    }
    if (KilStopped()) return @"Cancelled; input may have occurred.";
    if (!KilWindow(bundle, &window->pid, &window->id, &window->frame) || window->pid != current.pid || window->id != current.id)
        return @"Window changed. Input may have occurred; inspect before retrying.";
    NSData *image = KilCapture(window->id, window->pid, window->frame, &error);
    if (KilStopped()) return @"Cancelled; input may have occurred.";
    if (!image) return input ? @"Input sent but capture failed. Inspect before retrying." : error ?: @"Capture failed";
    KilResult(out, image.bytes, image.length, NULL);
    return nil;
}

void KilRun(const void *json, size_t len, Window *window, const void *flag, void *out) {
    @autoreleasepool {
        cancel = flag;
        stopped = NO;
        NSString *error = @"Computer requires macOS 14 or later.";
        @try {
            if (@available(macOS 14.0, *)) {
                error = perform([NSData dataWithBytes:json length:len], window, out);
            }
        } @catch (NSException *exception) {
            error = @"Computer failed. Inspect before retrying.";
        }
        cancel = NULL;
        if (error) KilResult(out, NULL, 0, error.UTF8String);
    }
}
