#import "panel_audio.h"
#import <AppKit/AppKit.h>
#import <dlfcn.h>
#import <mach-o/dyld.h>
#import <spawn.h>

extern char **environ;

static const char *const kOwn = "KILLI_SKYDIVE_OWN";
static const NSTimeInterval kPause = 1.2;
static const NSTimeInterval kFinish = 2;
static const NSUInteger kMaxFailures = 5;
static const NSInteger kNoSpeech = 1110;

static NSString *trimmed(NSString *text) {
    return [text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
}

static void emit(NSString *event, NSString *text) {
    NSData *json = [NSJSONSerialization dataWithJSONObject:@{@"event": event, @"text": text ?: @""}
                                                   options:0 error:NULL];
    NSMutableData *line = [json mutableCopy];
    [line appendBytes:"\n" length:1];
    const char *bytes = line.bytes;
    size_t left = line.length;
    while (left) {
        ssize_t wrote = write(STDOUT_FILENO, bytes, left);
        if (wrote < 0 && errno == EINTR) continue;
        if (wrote <= 0) return;
        bytes += wrote;
        left -= wrote;
    }
}

@interface SkydivePanel : NSPanel
@end

@implementation SkydivePanel
- (BOOL)canBecomeKeyWindow {
    return YES;
}
@end

@interface PanelInput : NSSegmentedControl
@end

@implementation PanelInput
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    return YES;
}
@end

@interface PanelButton : NSButton
@end

@implementation PanelButton
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    return YES;
}
@end

typedef NS_ENUM(NSInteger, InputMode) { Text, Authorizing, Listening, Muted };

API_AVAILABLE(macos(14.0))
@interface Skydive : NSObject <NSTextFieldDelegate, SFSpeechRecognizerDelegate>
@end

@implementation Skydive {
    NSPanel *_panel;
    NSSegmentedControl *_selector;
    NSTextField *_entry;
    NSTextField *_transcript;
    NSTextField *_label;
    NSButton *_submit;
    NSButton *_mic;
    InputMode _mode;
    NSString *_language;
    SFSpeechRecognizer *_recognizer;
    SFSpeechRecognitionTask *_task;
    PanelMicrophone *_microphone;
    NSTimer *_pause;
    NSMutableData *_input;
    NSString *_heard;
    NSString *_status;
    NSString *_reason;
    NSUInteger _round;
    NSUInteger _failures;
    NSTimeInterval _began;
    NSTimeInterval _escaped;
    BOOL _escapeDown;
    BOOL _finishing;
    BOOL _working;
}

- (void)open:(NSString *)language {
    _input = [NSMutableData data];
    [self build];
    [self selectInput:language];
    [NSTimer scheduledTimerWithTimeInterval:0.03 target:self selector:@selector(watchEscape)
                                       userInfo:nil repeats:YES];
}

- (NSButton *)button:(NSString *)symbol title:(NSString *)title action:(SEL)action x:(CGFloat)x {
    PanelButton *button = [PanelButton buttonWithImage:[NSImage imageWithSystemSymbolName:symbol
                                                                accessibilityDescription:title]
                                               target:self action:action];
    button.bordered = NO;
    button.toolTip = title;
    button.frame = NSMakeRect(x, 14, 32, 32);
    return button;
}

- (void)build {
    NSRect frame = NSMakeRect(0, 0, 568, 60);
    _panel = [[SkydivePanel alloc] initWithContentRect:frame
                                        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                          backing:NSBackingStoreBuffered defer:NO];
    _panel.level = NSStatusWindowLevel;
    _panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorStationary;
    _panel.hidesOnDeactivate = NO;
    _panel.becomesKeyOnlyIfNeeded = YES;
    _panel.movableByWindowBackground = YES;
    _panel.opaque = NO;
    _panel.backgroundColor = NSColor.clearColor;
    _panel.title = @"killi Skydive";

    NSVisualEffectView *back = [[NSVisualEffectView alloc] initWithFrame:frame];
    back.material = NSVisualEffectMaterialHUDWindow;
    back.state = NSVisualEffectStateActive;
    back.wantsLayer = YES;
    back.layer.cornerRadius = 22;
    back.layer.masksToBounds = YES;
    _panel.contentView = back;

    _selector = [PanelInput segmentedControlWithLabels:@[@"Text", @"Audio"]
        trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(switchInput)];
    _selector.frame = NSMakeRect(12, 16, 110, 28);
    _selector.accessibilityLabel = @"Skydive input";
    [_selector setToolTip:@"Type instead of listening" forSegment:0];
    [_selector setToolTip:@"Listen to the microphone" forSegment:1];
    [back addSubview:_selector];

    _entry = [NSTextField textFieldWithString:@""];
    _entry.frame = NSMakeRect(132, 27, 318, 25);
    _entry.bezelStyle = NSTextFieldRoundedBezel;
    _entry.usesSingleLineMode = YES;
    _entry.cell.sendsActionOnEndEditing = NO;
    _entry.placeholderString = @"Type an instruction and press Return";
    _entry.accessibilityLabel = @"Instruction";
    _entry.delegate = self;
    _entry.target = self;
    _entry.action = @selector(submitEntry);
    [back addSubview:_entry];
    _transcript = [NSTextField labelWithString:@""];
    _transcript.frame = NSMakeRect(134, 30, 316, 19);
    _transcript.lineBreakMode = NSLineBreakByTruncatingHead;
    [back addSubview:_transcript];
    _label = [NSTextField labelWithString:@""];
    _label.frame = NSMakeRect(134, 6, 316, 17);
    _label.font = [NSFont systemFontOfSize:12];
    _label.lineBreakMode = NSLineBreakByTruncatingTail;
    [back addSubview:_label];

    _submit = [self button:@"arrow.up.circle.fill" title:@"Send (Return)" action:@selector(submitEntry) x:456];
    _submit.enabled = NO;
    _mic = [self button:@"mic.fill" title:@"Mute" action:@selector(toggle) x:456];
    [back addSubview:_submit];
    [back addSubview:_mic];
    [back addSubview:[self button:@"stop.fill" title:@"Stop the task (Esc twice)" action:@selector(stop) x:490]];
    [back addSubview:[self button:@"xmark" title:@"Close Skydive" action:@selector(close) x:524]];

    NSRect screen = NSScreen.mainScreen.visibleFrame;
    [_panel setFrameOrigin:NSMakePoint(NSMidX(screen) - frame.size.width / 2,
                                       NSMaxY(screen) - frame.size.height - 8)];
    [_panel orderFrontRegardless];
}

- (void)render {
    BOOL text = _mode == Text;
    BOOL listening = _mode == Listening;
    _selector.selectedSegment = text ? 0 : 1;
    _entry.hidden = _submit.hidden = !text;
    _transcript.hidden = _mic.hidden = text;
    _mic.enabled = _mode != Authorizing;
    _mic.toolTip = listening ? @"Mute microphone" : @"Unmute microphone";
    _mic.image = [NSImage imageWithSystemSymbolName:listening ? @"mic.fill" : @"mic.slash.fill"
                           accessibilityDescription:_mic.toolTip];
    _mic.contentTintColor = listening ? NSColor.systemRedColor : NSColor.labelColor;
    NSString *voice = _mode == Authorizing ? @"Waiting for microphone and speech access…"
        : listening ? @"Listening…" : @"Microphone muted";
    _transcript.stringValue = _heard.length ? _heard : voice;
    _transcript.toolTip = _heard;
    NSString *feedback = _status.length ? _status : _working ? @"Working…" : @"Esc twice to stop the task";
    _label.stringValue = _reason ?: feedback;
    _label.toolTip = _reason ? [NSString stringWithFormat:@"%@\n%@", _reason, feedback] : feedback;
    _label.textColor = _reason || _status.length ? NSColor.labelColor : NSColor.secondaryLabelColor;
}

- (void)selectInput:(NSString *)language {
    if ([language isEqualToString:@"text"]) return [self textMode:nil];
    [self silence];
    _language = language.length ? language : nil;
    [self authorize];
}

- (void)switchInput {
    if (_selector.selectedSegment == 0) {
        if (_mode != Text) [self textMode:nil];
        else [self focusEntry];
    } else if (_mode == Text) {
        [self authorize];
    }
}

- (void)focusEntry {
    [_panel makeKeyWindow];
    [_panel makeFirstResponder:_entry];
}

- (void)textMode:(NSString *)reason {
    [self silence];
    _recognizer = nil;
    _mode = Text;
    _reason = reason;
    [self render];
    [self focusEntry];
    emit(@"ready", @"text");
    if (!reason) return;
    NSUInteger round = _round;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        if (round != self->_round) return;
        self->_reason = nil;
        [self render];
    });
}

- (void)authorize {
    _mode = Authorizing;
    _reason = nil;
    [_panel makeFirstResponder:nil];
    [self render];
    NSString *name = _language ?: NSLocale.preferredLanguages.firstObject ?: @"en-US";
    NSLocale *locale = [NSLocale localeWithLocaleIdentifier:name];
    _recognizer = [[SFSpeechRecognizer alloc] initWithLocale:locale];
    NSLocale *supported = _recognizer.locale;
    if (![supported.languageCode isEqualToString:locale.languageCode] ||
        (_language && locale.regionCode && ![supported.regionCode isEqualToString:locale.regionCode])) {
        _language = nil;
        return [self textMode:[NSString stringWithFormat:@"%@ unsupported. Audio retries in Mac language.", name]];
    }
    NSUInteger round = ++_round;
    [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL allowed) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (round != self->_round) return;
            if (!allowed) return [self textMode:@"Allow Microphone access in System Settings."];
            [SFSpeechRecognizer requestAuthorization:^(SFSpeechRecognizerAuthorizationStatus status) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (round != self->_round) return;
                    if (status != SFSpeechRecognizerAuthorizationStatusAuthorized)
                        return [self textMode:@"Allow Speech Recognition in System Settings."];
                    [self ready];
                });
            }];
        });
    }];
}

- (void)ready {
    _recognizer.delegate = self;
    _failures = 0;
    [self listen];
    if (_mode == Listening)
        emit(@"ready", [NSString stringWithFormat:@"%@, %@", _recognizer.locale.localeIdentifier,
            _recognizer.supportsOnDeviceRecognition ? @"recognized on this Mac" : @"recognized by Apple's servers"]);
}

- (void)speechRecognizer:(SFSpeechRecognizer *)recognizer availabilityDidChange:(BOOL)available {
    if (_recognizer == recognizer && !available)
        [self textMode:@"Speech unavailable. Select Audio to retry."];
}

- (void)listen {
    if (!_recognizer.available) return [self textMode:@"Speech unavailable. Select Audio to retry."];
    _microphone = [PanelMicrophone new];
    NSString *error = [_microphone start];
    if (error) return [self textMode:error];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(deviceChanged:)
        name:AVAudioEngineConfigurationChangeNotification object:_microphone.engine];
    _mode = Listening;
    [self begin];
}

- (void)deviceChanged:(NSNotification *)note {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (note.object != self->_microphone.engine) return;
        [self silence];
        [self listen];
    });
}

- (void)silence {
    [self drop];
    if (!_microphone) return;
    [NSNotificationCenter.defaultCenter removeObserver:self
        name:AVAudioEngineConfigurationChangeNotification object:_microphone.engine];
    [_microphone stop];
    _microphone = nil;
}

- (void)drop {
    _round++;
    [_pause invalidate];
    _pause = nil;
    _finishing = NO;
    [_microphone feed:nil];
    [_task cancel];
    _task = nil;
    _heard = @"";
}

- (void)begin {
    [self drop];
    [self render];
    if (_mode != Listening) return;
    SFSpeechAudioBufferRecognitionRequest *request = [SFSpeechAudioBufferRecognitionRequest new];
    request.shouldReportPartialResults = YES;
    request.requiresOnDeviceRecognition = _recognizer.supportsOnDeviceRecognition;
    request.addsPunctuation = YES;
    request.taskHint = SFSpeechRecognitionTaskHintDictation;
    _began = NSProcessInfo.processInfo.systemUptime;
    NSUInteger round = _round;
    _task = [_recognizer recognitionTaskWithRequest:request
        resultHandler:^(SFSpeechRecognitionResult *result, NSError *error) {
            if (round != self->_round) return;
            if (result) [self hear:result];
            else if (error) [self recover:error];
        }];
    [_microphone feed:request];
}

- (void)hear:(SFSpeechRecognitionResult *)result {
    NSString *text = result.bestTranscription.formattedString;
    if (text.length && ![text isEqualToString:_heard]) {
        _heard = text;
        _failures = 0;
        if (!_finishing) [self after:kPause do:@selector(finish)];
        [self render];
    }
    if (result.final) [self send];
}

- (void)after:(NSTimeInterval)seconds do:(SEL)action {
    [_pause invalidate];
    _pause = [NSTimer scheduledTimerWithTimeInterval:seconds target:self selector:action
                                            userInfo:nil repeats:NO];
}

- (void)finish {
    _finishing = YES;
    [_microphone feed:nil];
    [self after:kFinish do:@selector(send)];
}

- (void)recover:(NSError *)error {
    [self drop];
    if (NSProcessInfo.processInfo.systemUptime - _began > 10) _failures = 0;
    if (error.code != kNoSpeech && ++_failures >= kMaxFailures)
        return [self textMode:@"Speech recognition failed. Select Audio to retry."];
    NSUInteger round = _round;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 2), dispatch_get_main_queue(), ^{
        if (round == self->_round) [self begin];
    });
}

- (void)send {
    NSString *text = trimmed(_heard);
    if (text.length) emit(@"say", text);
    [self begin];
}

- (void)controlTextDidChange:(NSNotification *)note {
    _submit.enabled = trimmed(_entry.stringValue).length > 0;
}

- (BOOL)control:(NSControl *)control textView:(NSTextView *)view doCommandBySelector:(SEL)action {
    return action == @selector(cancelOperation:) && !view.hasMarkedText;
}

- (void)submitEntry {
    if (_mode != Text) return;
    [_entry validateEditing];
    NSString *text = trimmed(_entry.stringValue);
    if (text.length) {
        emit(@"say", text);
        _entry.stringValue = @"";
        _submit.enabled = NO;
        _reason = nil;
        _status = text;
        [self render];
    }
    [self focusEntry];
}

- (void)toggle {
    if (_mode == Listening) {
        [self silence];
        _mode = Muted;
        [self render];
    } else if (_mode == Muted) {
        [self listen];
    }
}

- (void)stop {
    emit(@"stop", nil);
    if (_mode == Authorizing) return [self textMode:nil];
    if (_mode == Listening) {
        [self silence];
        [self listen];
    }
}

- (void)close {
    [self silence];
    exit(0);
}

- (void)watchEscape {
    BOOL down = CGEventSourceKeyState(kCGEventSourceStateHIDSystemState, 53);
    if (down && !_escapeDown) {
        NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
        if (now - _escaped <= 1) {
            _escaped = 0;
            [self stop];
        } else {
            _escaped = now;
        }
    }
    _escapeDown = down;
}

- (void)receive:(NSData *)data {
    if (!data.length) return [self close];
    [_input appendData:data];
    NSData *newline = [NSData dataWithBytes:"\n" length:1];
    for (;;) {
        NSRange end = [_input rangeOfData:newline options:0 range:NSMakeRange(0, _input.length)];
        if (end.location == NSNotFound) break;
        NSDictionary *state = [NSJSONSerialization
            JSONObjectWithData:[_input subdataWithRange:NSMakeRange(0, end.location)] options:0 error:NULL];
        [_input replaceBytesInRange:NSMakeRange(0, NSMaxRange(end)) withBytes:NULL length:0];
        if (![state isKindOfClass:NSDictionary.class]) continue;
        if ([state[@"input"] isKindOfClass:NSString.class]) {
            [self selectInput:state[@"input"]];
            continue;
        }
        _working = [state[@"working"] boolValue];
        _status = [state[@"text"] isKindOfClass:NSString.class] ? state[@"text"] : @"";
        if (_working) _reason = nil;
    }
    [self render];
}

@end

static int refuse(NSString *reason) {
    emit(@"error", reason);
    return 1;
}

static int becomeOwnApp(const char *language) {
    char path[4096];
    uint32_t size = sizeof path;
    int (*disclaim)(posix_spawnattr_t *, int) = dlsym(RTLD_DEFAULT, "responsibility_spawnattrs_setdisclaim");
    posix_spawnattr_t attributes;
    if (!disclaim || _NSGetExecutablePath(path, &size) || posix_spawnattr_init(&attributes))
        return refuse(@"Skydive can't ask macOS for the microphone.");
    char *const args[] = {path, "skydive-panel", (char *)language, NULL};
    pid_t pid;
    setenv(kOwn, "1", 1);
    if (!posix_spawnattr_setflags(&attributes, POSIX_SPAWN_SETEXEC) && !disclaim(&attributes, 1))
        posix_spawn(&pid, path, NULL, &attributes, args, environ);
    posix_spawnattr_destroy(&attributes);
    return refuse(@"Skydive can't start its panel.");
}

int KilPanel(const char *language) {
    @autoreleasepool {
        if (@available(macOS 14.0, *)) {
            if (!getenv(kOwn)) return becomeOwnApp(language);
            [NSApplication sharedApplication];
            NSApp.activationPolicy = NSApplicationActivationPolicyAccessory;
            Skydive *skydive = [Skydive new];
            dispatch_async(dispatch_get_main_queue(), ^{ [skydive open:@(language)]; });
            NSFileHandle.fileHandleWithStandardInput.readabilityHandler = ^(NSFileHandle *handle) {
                NSData *data = handle.availableData;
                if (!data.length) handle.readabilityHandler = nil;
                dispatch_async(dispatch_get_main_queue(), ^{ [skydive receive:data]; });
            };
            [NSApp run];
            return 0;
        }
        return refuse(@"Skydive needs macOS 14 or later.");
    }
}
