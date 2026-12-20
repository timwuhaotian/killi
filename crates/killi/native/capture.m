#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>

static BOOL validFrame(CGRect frame) {
    return isfinite(frame.origin.x) && isfinite(frame.origin.y) &&
           isfinite(frame.size.width) && isfinite(frame.size.height) &&
           frame.size.width > 0 && frame.size.height > 0;
}

BOOL KilWindow(NSString *bundle, pid_t *pid, CGWindowID *wid, CGRect *frame) {
    @autoreleasepool {
        @try {
            NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
            pid_t owner = app.processIdentifier;
            if (owner <= 0 || ![app.bundleIdentifier isEqualToString:bundle]) return NO;

            NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
                kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
                kCGNullWindowID));
            for (NSDictionary *window in windows) {
                if (![window[(__bridge id)kCGWindowLayer] isEqual:@0] ||
                    ![window[(__bridge id)kCGWindowIsOnscreen] boolValue] ||
                    [window[(__bridge id)kCGWindowAlpha] doubleValue] <= 0) continue;
                CGRect bounds;
                NSDictionary *rect = window[(__bridge id)kCGWindowBounds];
                if (!rect || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)rect, &bounds) ||
                    !validFrame(bounds)) continue;
                CGWindowID number = [window[(__bridge id)kCGWindowNumber] unsignedIntValue];
                if (!number || [window[(__bridge id)kCGWindowOwnerPID] intValue] != owner) return NO;
                *pid = owner;
                *wid = number;
                *frame = bounds;
                return YES;
            }
        } @catch (NSException *exception) {
            return NO;
        }
        return NO;
    }
}

CGSize KilSize(CGSize size) {
    CGFloat longest = MAX(size.width, size.height);
    if (longest > 1280) {
        size.width = size.width * 1280 / longest;
        size.height = size.height * 1280 / longest;
    }
    return CGSizeMake(MAX(1, floor(size.width)), MAX(1, floor(size.height)));
}

static NSData *jpeg(CGImageRef image) {
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef destination = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)data, CFSTR("public.jpeg"), 1, NULL);
    if (!destination) return nil;
    @try {
        NSDictionary *options = @{(__bridge id)kCGImageDestinationLossyCompressionQuality: @0.72};
        CGImageDestinationAddImage(destination, image, (__bridge CFDictionaryRef)options);
        return CGImageDestinationFinalize(destination) && data.length ? data : nil;
    } @finally {
        CFRelease(destination);
    }
}

static NSData *capture(CGWindowID wid, pid_t pid, CGRect frame, NSString **error)
    API_AVAILABLE(macos(14.0)) {
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC);
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block SCShareableContent *content;
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
        completionHandler:^(SCShareableContent *value, NSError *failure) {
            if (!failure) content = value;
            dispatch_semaphore_signal(done);
        }];
    if (dispatch_semaphore_wait(done, deadline)) {
        *error = @"Window lookup timed out";
        return nil;
    }
    if (!content) {
        *error = @"Cannot list windows; check Screen Recording permission";
        return nil;
    }
    SCWindow *target = nil;
    for (SCWindow *window in content.windows) {
        if (window.windowID == wid && window.owningApplication.processID == pid &&
            window.onScreen && window.windowLayer == 0 && CGRectEqualToRect(window.frame, frame)) {
            target = window;
            break;
        }
    }
    if (!target) {
        *error = @"Window changed or is no longer visible";
        return nil;
    }
    SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:target];
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    CGSize size = KilSize(frame.size);
    config.width = size.width;
    config.height = size.height;
    config.scalesToFit = YES;
    config.ignoreShadowsSingleWindow = YES;
    config.showsCursor = NO;
    if (@available(macOS 14.2, *)) config.includeChildWindows = NO;

    __block NSData *result;
    [SCScreenshotManager captureImageWithFilter:filter configuration:config
        completionHandler:^(CGImageRef image, NSError *failure) {
            @autoreleasepool {
                @try {
                    if (!failure && image && CGImageGetWidth(image) == size.width &&
                        CGImageGetHeight(image) == size.height) result = jpeg(image);
                } @catch (NSException *exception) {
                    result = nil;
                }
            }
            dispatch_semaphore_signal(done);
        }];
    if (dispatch_semaphore_wait(done, deadline)) {
        *error = @"Window capture timed out";
        return nil;
    }
    if (!result) *error = @"Window capture failed";
    return result;
}

NSData *KilCapture(CGWindowID wid, pid_t pid, CGRect frame, NSString **error) {
    @autoreleasepool {
        NSString *failure = nil;
        @try {
            if (@available(macOS 14.0, *)) {
                if (wid && pid > 0 && validFrame(frame)) {
                    NSData *data = capture(wid, pid, frame, &failure);
                    if (data) return data;
                } else {
                    failure = @"Invalid window";
                }
            } else {
                failure = @"Window capture requires macOS 14 or later";
            }
        } @catch (NSException *exception) {
            failure = @"Window capture failed";
        }
        if (error) *error = failure;
        return nil;
    }
}
