#import <Foundation/Foundation.h>
#import <ApplicationServices/ApplicationServices.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Carbon/Carbon.h>

extern BOOL KilWindow(pid_t *pid, CGWindowID *wid, CGRect *frame);
extern BOOL KilStopped(void);
extern CGSize KilSize(CGSize size);

typedef struct {
    pid_t pid;
    CGWindowID wid;
    CGRect frame;
} Target;

static BOOL fail(NSString **error, NSString *reason) {
    if (error) *error = reason;
    return NO;
}

static BOOL ready(Target target, NSString **error) {
    if (KilStopped()) return fail(error, @"cancelled");
    pid_t pid;
    CGWindowID wid;
    CGRect frame;
    if (!KilWindow(&pid, &wid, &frame) || pid != target.pid ||
        wid != target.wid || !CGRectEqualToRect(frame, target.frame))
        return fail(error, @"front window changed; capture again");
    return !KilStopped() || fail(error, @"cancelled");
}

static BOOL integer(id value, int min, int max, int *out) {
    if (![value isKindOfClass:NSNumber.class] ||
        CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID()) return NO;
    double n = [value doubleValue];
    if (!isfinite(n) || n < min || n > max || n != floor(n)) return NO;
    *out = (int)n;
    return YES;
}

static BOOL point(CGRect frame, id x, id y, CGPoint *out) {
    double w = frame.size.width, h = frame.size.height;
    CGSize size = KilSize(frame.size);
    double width = size.width, height = size.height;
    int i, j;
    if (!integer(x, 0, width - 1, &i) || !integer(y, 0, height - 1, &j)) return NO;
    *out = CGPointMake(frame.origin.x + (i + 0.5) * w / width,
                       frame.origin.y + (j + 0.5) * h / height);
    return CGRectContainsPoint(frame, *out);
}

static BOOL isKey(CGEventRef event) {
    CGEventType type = CGEventGetType(event);
    return type == kCGEventKeyDown || type == kCGEventKeyUp;
}

static BOOL hits(pid_t pid, CGPoint at) {
    AXUIElementRef system = AXUIElementCreateSystemWide(), element = NULL;
    if (!system) return NO;
    pid_t owner = 0;
    if (AXUIElementCopyElementAtPosition(system, at.x, at.y, &element) == kAXErrorSuccess && element)
        AXUIElementGetPid(element, &owner);
    if (element) CFRelease(element);
    CFRelease(system);
    return owner == pid;
}

static BOOL reaches(Target target, NSArray *windows, CGPoint at) {
    BOOL covered = NO;
    for (NSDictionary *window in windows) {
        CGRect bounds;
        NSDictionary *rect = window[(__bridge id)kCGWindowBounds];
        if ([window[(__bridge id)kCGWindowLayer] intValue] >= CGWindowLevelForKey(kCGCursorWindowLevelKey) ||
            [window[(__bridge id)kCGWindowAlpha] doubleValue] <= 0 || !rect ||
            !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)rect, &bounds) ||
            !CGRectContainsPoint(bounds, at)) continue;
        if ([window[(__bridge id)kCGWindowOwnerPID] intValue] == target.pid)
            return [window[(__bridge id)kCGWindowNumber] unsignedIntValue] == target.wid &&
                (!covered || hits(target.pid, at));
        covered = YES;
    }
    return NO;
}

static CGPoint step(CGPoint from, CGPoint to, int i, int steps) {
    double t = steps ? (double)i / steps : 0;
    return CGPointMake(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
}

static BOOL clearPath(Target target, CGPoint from, CGPoint to, int steps, NSString **error) {
    if (KilStopped()) return fail(error, @"cancelled");
    NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    for (int i = 0; i <= steps; i++) {
        if (KilStopped()) return fail(error, @"cancelled");
        if (!reaches(target, windows, step(from, to, i, steps)))
            return fail(error, @"another window, such as the Skydive panel, covers that point");
    }
    return YES;
}

static BOOL pointerAt(CGPoint expected) {
    CGEventRef current = CGEventCreate(NULL);
    if (!current) return NO;
    CGPoint at = CGEventGetLocation(current);
    CFRelease(current);
    return fabs(at.x - expected.x) <= 1 && fabs(at.y - expected.y) <= 1;
}

static void post(Target target, CGEventRef event) {
    CGEventSetTimestamp(event, clock_gettime_nsec_np(CLOCK_UPTIME_RAW));
    if (isKey(event)) CGEventPostToPid(target.pid, event);
    else CGEventPost(kCGHIDEventTap, event);
}

static BOOL postIfReady(Target target, CGEventRef event, CGPoint previous, NSString **error) {
    BOOL mouse = !isKey(event);
    if (mouse) {
        CGPoint at = CGEventGetLocation(event);
        if (!clearPath(target, at, at, 0, error)) return NO;
    }
    if (!ready(target, error)) return NO;
    if (mouse) {
        CGEventType type = CGEventGetType(event);
        if (CGEventSourceButtonState(kCGEventSourceStateHIDSystemState, kCGMouseButtonRight) ||
            CGEventSourceButtonState(kCGEventSourceStateHIDSystemState, kCGMouseButtonCenter) ||
            (type != kCGEventLeftMouseDragged &&
             CGEventSourceButtonState(kCGEventSourceStateHIDSystemState, kCGMouseButtonLeft)))
            return fail(error, @"mouse button held; input stopped");
        if (type != kCGEventMouseMoved && !pointerAt(previous))
            return fail(error, @"pointer moved; input stopped");
        if (KilStopped()) return fail(error, @"cancelled");
    }
    post(target, event);
    return YES;
}

static BOOL hover(Target target, CGPoint at, NSString **error) {
    CGEventRef event = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, at, kCGMouseButtonLeft);
    if (!event) return fail(error, @"cannot create input event");
    @try {
        CGEventSetFlags(event, 0);
        if (!postIfReady(target, event, at, error)) return NO;
    } @finally {
        CFRelease(event);
    }
    usleep(20000);
    return YES;
}

static BOOL sendEvent(Target target, CF_CONSUMED CGEventRef event, CF_CONSUMED CGEventRef up,
                      int steps, NSString **error) {
    BOOL pressed = NO;
    @try {
        if (!event || (steps && !up)) return fail(error, @"cannot create input event");
        CGPoint from = CGEventGetLocation(event), to = from;
        if (steps > 1) {
            to = CGEventGetLocation(up);
            CGEventSetLocation(up, from);
            if (!clearPath(target, from, to, steps, error)) return NO;
        }
        if (!isKey(event) && CGEventGetType(event) != kCGEventMouseMoved &&
            (!up || CGEventGetIntegerValueField(event, kCGMouseEventClickState) == 1) &&
            !hover(target, from, error)) return NO;
        if (!postIfReady(target, event, from, error)) return NO;
        pressed = up != NULL;
        if (steps > 1) {
            CGEventSetType(event, kCGEventLeftMouseDragged);
            for (int i = 1; i <= steps; i++) {
                CGPoint p = step(from, to, i, steps);
                CGEventSetLocation(event, p);
                if (!postIfReady(target, event, CGEventGetLocation(up), error)) return NO;
                CGEventSetLocation(up, p);
                usleep(8000);
            }
        }
    } @finally {
        if (pressed) post(target, up);
        if (event) CFRelease(event);
        if (up) CFRelease(up);
    }
    return !KilStopped() || fail(error, @"cancelled");
}

static BOOL keyboard(Target target, CGKeyCode code, CGEventFlags flags,
                     const UniChar *chars, NSUInteger count, NSString **error) {
    CGEventRef down = CGEventCreateKeyboardEvent(NULL, code, true);
    CGEventRef up = CGEventCreateKeyboardEvent(NULL, code, false);
    if (down && up) {
        CGEventSetFlags(down, flags);
        CGEventSetFlags(up, flags);
        if (count) {
            CGEventKeyboardSetUnicodeString(down, count, chars);
            CGEventKeyboardSetUnicodeString(up, count, chars);
        }
    }
    return sendEvent(target, down, up, 1, error);
}

static BOOL sendText(Target target, NSString *text, NSString **error) {
    if (![text isKindOfClass:NSString.class] || !text.length || text.length > 640 ||
        ![text canBeConvertedToEncoding:NSUTF8StringEncoding])
        return fail(error, @"text must be 1 to 640 characters");
    for (NSUInteger i = 0; i < text.length; i++) {
        unichar c = [text characterAtIndex:i];
        if (c < 32 || (c >= 127 && c <= 159) || (c >= 0xf700 && c <= 0xf8ff))
            return fail(error, @"use key for control characters");
    }
    for (NSUInteger i = 0; i < text.length;) {
        UniChar chars[20];
        NSUInteger n = MIN(20, text.length - i);
        [text getCharacters:chars range:NSMakeRange(i, n)];
        if (CFStringIsSurrogateHighCharacter(chars[n - 1])) n--;
        if (!n) return fail(error, @"invalid text");
        if (!keyboard(target, 0, 0, chars, n, error)) return NO;
        i += n;
    }
    return YES;
}

static BOOL key(Target target, NSString *key, NSString **error) {
    if (![key isKindOfClass:NSString.class] || !key.length || key.length > 64)
        return fail(error, @"invalid key");
    NSArray<NSString *> *parts = [key.lowercaseString componentsSeparatedByString:@"+"];
    NSDictionary *modifiers = @{
        @"cmd": @(kCGEventFlagMaskCommand), @"command": @(kCGEventFlagMaskCommand),
        @"ctrl": @(kCGEventFlagMaskControl), @"control": @(kCGEventFlagMaskControl),
        @"alt": @(kCGEventFlagMaskAlternate), @"option": @(kCGEventFlagMaskAlternate),
        @"shift": @(kCGEventFlagMaskShift)
    };
    CGEventFlags flags = 0;
    for (NSUInteger i = 0; i + 1 < parts.count; i++) {
        CGEventFlags flag = [modifiers[parts[i]] unsignedLongLongValue];
        if (!flag || (flags & flag)) return fail(error, @"invalid key modifier");
        flags |= flag;
    }
    NSString *name = parts.lastObject;
    NSDictionary *special = @{
        @"return": @(kVK_Return), @"enter": @(kVK_Return), @"tab": @(kVK_Tab),
        @"space": @(kVK_Space), @"esc": @(kVK_Escape), @"escape": @(kVK_Escape),
        @"backspace": @(kVK_Delete), @"delete": @(kVK_Delete), @"forwarddelete": @(kVK_ForwardDelete),
        @"left": @(kVK_LeftArrow), @"right": @(kVK_RightArrow),
        @"up": @(kVK_UpArrow), @"down": @(kVK_DownArrow),
        @"home": @(kVK_Home), @"end": @(kVK_End), @"pageup": @(kVK_PageUp), @"pagedown": @(kVK_PageDown)
    };
    NSNumber *code = special[name];
    if (!code && name.length == 1) {
        NSString *layout = @"asdfhgzxcv bqwerty123465=97-80]ou[ip lkj;'\\,/nm. `";
        NSRange match = [layout rangeOfString:name];
        if (match.location != NSNotFound && ![name isEqual:@" "]) code = @(match.location);
    }
    BOOL systemKey = [@[@"tab", @"space", @"q", @"h", @"esc", @"escape", @"`"] containsObject:name] ||
        ((flags & kCGEventFlagMaskShift) && [@[@"3", @"4", @"5", @"6"] containsObject:name]);
    if (!code || ((flags & kCGEventFlagMaskCommand) && systemKey))
        return fail(error, @"unsupported key combination");
    return keyboard(target, code.unsignedShortValue, flags, NULL, 0, error);
}

BOOL KilInput(NSDictionary *args, pid_t pid, CGWindowID wid, CGRect frame, NSString **error) {
    if (![args isKindOfClass:NSDictionary.class] || pid <= 0 || !wid ||
        !isfinite(frame.origin.x) || !isfinite(frame.origin.y) ||
        !isfinite(frame.size.width) || !isfinite(frame.size.height) ||
        frame.size.width <= 0 || frame.size.height <= 0) return fail(error, @"invalid target");
    NSString *action = args[@"action"];
    if (![action isKindOfClass:NSString.class]) return fail(error, @"invalid action");
    Target target = {pid, wid, frame};
    if (KilStopped()) return fail(error, @"cancelled");
    if ([action isEqual:@"type"]) return sendText(target, args[@"text"], error);
    if ([action isEqual:@"key"]) return key(target, args[@"key"], error);

    CGPoint from, to;
    if (!point(frame, args[@"x"], args[@"y"], &from)) return fail(error, @"invalid window coordinates");
    if ([action isEqual:@"move"] || [action isEqual:@"scroll"]) {
        CGEventRef event;
        if ([action isEqual:@"move"]) {
            event = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, from, kCGMouseButtonLeft);
        } else {
            int dy;
            if (!integer(args[@"dy"], -10000, 10000, &dy) || !dy) return fail(error, @"invalid scroll distance");
            event = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 1, -dy);
            if (event) CGEventSetLocation(event, from);
        }
        if (event) CGEventSetFlags(event, 0);
        return sendEvent(target, event, NULL, 0, error);
    }
    BOOL drag = [action isEqual:@"drag"], right = [action isEqual:@"right_click"];
    BOOL twice = [action isEqual:@"double_click"];
    if (!drag && !right && !twice && ![action isEqual:@"click"]) return fail(error, @"unknown action");
    to = from;
    if (drag && !point(frame, args[@"to_x"], args[@"to_y"], &to)) return fail(error, @"invalid drag destination");
    CGMouseButton button = right ? kCGMouseButtonRight : kCGMouseButtonLeft;
    for (int i = 1; i <= (twice ? 2 : 1); i++) {
        CGEventRef down = CGEventCreateMouseEvent(NULL, right ? kCGEventRightMouseDown : kCGEventLeftMouseDown, from, button);
        CGEventRef up = CGEventCreateMouseEvent(NULL, right ? kCGEventRightMouseUp : kCGEventLeftMouseUp, to, button);
        if (down && up) {
            CGEventSetFlags(down, 0);
            CGEventSetFlags(up, 0);
            CGEventSetIntegerValueField(down, kCGMouseEventClickState, i);
            CGEventSetIntegerValueField(up, kCGMouseEventClickState, i);
        }
        if (!sendEvent(target, down, up, drag ? 12 : 1, error)) return NO;
    }
    return YES;
}
