#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <Speech/Speech.h>
#import <dlfcn.h>
#import <mach-o/dyld.h>
#import <spawn.h>

extern char **environ;

static const char *const kOwn = "KILLI_SKYDIVE_OWN";
static const NSTimeInterval kPause = 1.2;
static const NSTimeInterval kFinish = 2;
static const NSUInteger kMaxFailures = 5;
static const NSInteger kNoSpeech = 1110;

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

@interface PanelButton : NSButton
@end

@implementation PanelButton
- (BOOL)acceptsFirstMouse:(NSEvent *)event {
    return YES;
}
@end

API_AVAILABLE(macos(14.0))
@interface Skydive : NSObject
@end

@implementation Skydive {
    NSPanel *_panel;
    NSTextField *_label;
    NSTextField *_entry;
    NSButton *_mic;
    SFSpeechRecognizer *_recognizer;
    SFSpeechAudioBufferRecognitionRequest *_request;
    SFSpeechRecognitionTask *_task;
    NSMutableArray<AVAudioPCMBuffer *> *_held;
    AVAudioEngine *_engine;
    NSTimer *_pause;
    NSMutableData *_input;
    NSString *_heard;
    NSString *_status;
    NSString *_waiting;
    NSUInteger _round;
    NSUInteger _failures;
    NSTimeInterval _began;
    NSTimeInterval _escaped;
    BOOL _escapeDown;
    BOOL _listening;
    BOOL _finishing;
    BOOL _working;
    BOOL _textMode;
}

- (instancetype)initWithRecognizer:(SFSpeechRecognizer *)recognizer {
    if ((self = [super init])) {
        _recognizer = recognizer;
        _engine = [AVAudioEngine new];
        _input = [NSMutableData data];
        _held = [NSMutableArray array];
        _heard = @"";
        _status = @"";
        _waiting = @"Waiting for microphone and speech permission…";
        [self build];
        [self render];
        [NSTimer scheduledTimerWithTimeInterval:0.03 target:self selector:@selector(watchEscape)
                                           userInfo:nil repeats:YES];
    }
    return self;
}

- (NSButton *)button:(NSString *)symbol title:(NSString *)title action:(SEL)action x:(CGFloat)x {
    PanelButton *button = [PanelButton buttonWithImage:[NSImage imageWithSystemSymbolName:symbol
                                                                accessibilityDescription:title]
                                               target:self action:action];
    button.bordered = NO;
    button.toolTip = title;
    button.frame = NSMakeRect(x, 14, 28, 28);
    return button;
}

- (void)build {
    NSRect frame = NSMakeRect(0, 0, 480, 56);
    _panel = [[NSPanel alloc] initWithContentRect:frame
                                        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                          backing:NSBackingStoreBuffered defer:NO];
    _panel.level = NSStatusWindowLevel;
    _panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorStationary;
    _panel.hidesOnDeactivate = NO;
    _panel.movableByWindowBackground = YES;
    _panel.opaque = NO;
    _panel.backgroundColor = NSColor.clearColor;
    _panel.title = @"killi Skydive";

    NSVisualEffectView *back = [[NSVisualEffectView alloc] initWithFrame:frame];
    back.material = NSVisualEffectMaterialHUDWindow;
    back.state = NSVisualEffectStateActive;
    back.wantsLayer = YES;
    back.layer.cornerRadius = 28;
    back.layer.masksToBounds = YES;
    _panel.contentView = back;

    _mic = [self button:@"mic.fill" title:@"Mute" action:@selector(toggle) x:16];
    _entry = [[NSTextField alloc] initWithFrame:NSMakeRect(54, 25, 338, 26)];
    _entry.placeholderString = @"Type an instruction and press Return";
    _entry.font = [NSFont systemFontOfSize:13];
    _entry.target = self;
    _entry.action = @selector(submitEntry);
    _entry.hidden = YES;
    [back addSubview:_entry];
    _label = [NSTextField wrappingLabelWithString:@""];
    _label.selectable = NO;
    _label.maximumNumberOfLines = 2;
    _label.cell.truncatesLastVisibleLine = YES;
    _label.font = [NSFont systemFontOfSize:13];
    _label.frame = NSMakeRect(54, 10, 340, 36);
    [back addSubview:_mic];
    [back addSubview:_label];
    [back addSubview:[self button:@"stop.fill" title:@"Stop the task" action:@selector(stop) x:402]];
    [back addSubview:[self button:@"xmark" title:@"Close Skydive" action:@selector(close) x:436]];

    NSRect screen = NSScreen.mainScreen.visibleFrame;
    [_panel setFrameOrigin:NSMakePoint(NSMidX(screen) - frame.size.width / 2,
                                       NSMaxY(screen) - frame.size.height - 8)];
    [_panel orderFrontRegardless];
}

- (CGFloat)heightOf:(NSString *)text {
    return ceil([text boundingRectWithSize:NSMakeSize(334, CGFLOAT_MAX)
                                   options:NSStringDrawingUsesLineFragmentOrigin
                                attributes:@{NSFontAttributeName: _label.font}].size.height);
}

- (void)render {
    if (_textMode) {
        _entry.hidden = NO;
        _label.maximumNumberOfLines = 1;
        _label.font = [NSFont systemFontOfSize:11];
        _label.stringValue = _status.length ? _status : (_working ? @"Working…" : @"Ready");
        _label.textColor = NSColor.secondaryLabelColor;
        _label.frame = NSMakeRect(54, 3, 340, 22);
        _mic.image = [NSImage imageWithSystemSymbolName:@"mic.slash.fill" accessibilityDescription:@"Microphone unavailable"];
        _mic.contentTintColor = NSColor.secondaryLabelColor;
        return;
    }
    _entry.hidden = YES;
    _label.maximumNumberOfLines = 2;
    _label.font = [NSFont systemFontOfSize:13];
    NSString *text = _heard;
    while (text.length && [self heightOf:text] > 36) {
        NSUInteger cut = NSMaxRange([text rangeOfComposedCharacterSequencesForRange:NSMakeRange(0, MIN(8, text.length))]);
        text = [@"…" stringByAppendingString:[text substringFromIndex:cut]];
    }
    if (!text.length) text = _waiting;
    if (!text.length) text = _status;
    if (!text.length) text = _working ? @"Working…" : _listening ? @"Listening…" : @"Muted";
    CGFloat height = MIN(36, [self heightOf:text]);
    _label.stringValue = text;
    _label.textColor = _heard.length ? NSColor.labelColor : NSColor.secondaryLabelColor;
    _label.frame = NSMakeRect(54, (56 - height) / 2, 340, height);
    _mic.image = [NSImage imageWithSystemSymbolName:_listening ? @"mic.fill" : @"mic.slash.fill"
                           accessibilityDescription:_listening ? @"Mute" : @"Listen"];
    _mic.toolTip = _listening ? @"Mute" : @"Listen";
    _mic.contentTintColor = _listening ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
}

- (void)textMode:(NSString *)reason {
    [self silence];
    _textMode = YES;
    _waiting = @"";
    _status = reason;
    _mic.enabled = NO;
    _mic.toolTip = reason;
    emit(@"ready", @"text");
    [_panel makeKeyWindow];
    [_panel makeFirstResponder:_entry];
    [self render];
}

- (void)authorize {
    [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL allowed) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!allowed)
                return [self textMode:@"No microphone access — type below and press Return"];
            [SFSpeechRecognizer requestAuthorization:^(SFSpeechRecognizerAuthorizationStatus status) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (status != SFSpeechRecognizerAuthorizationStatusAuthorized)
                        return [self textMode:@"Speech recognition is off — type below and press Return"];
                    [self ready];
                });
            }];
        });
    }];
}

- (void)ready {
    if (!_recognizer.available)
        return [self textMode:@"Speech recognition unavailable — type below and press Return"];
    _waiting = @"";
    [self listen];
    [NSNotificationCenter.defaultCenter addObserverForName:AVAudioEngineConfigurationChangeNotification
        object:_engine queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
            if (!self->_listening) return;
            [self send];
            [self silence];
            [self listen];
        }];
    if (_listening)
        emit(@"ready", [NSString stringWithFormat:@"%@, %@", _recognizer.locale.localeIdentifier,
            _recognizer.supportsOnDeviceRecognition ? @"recognized on this Mac" : @"recognized by Apple's servers"]);
}

- (void)listen {
    if (_textMode) return;
    NSError *error = nil;
    @try {
        AVAudioInputNode *input = _engine.inputNode;
        AVAudioFormat *format = [input outputFormatForBus:0];
        if (format.sampleRate <= 0 || !format.channelCount)
            return [self textMode:@"No microphone connected — type below and press Return"];
        __weak Skydive *weak = self;
        [input installTapOnBus:0 bufferSize:1024 format:format
            block:^(AVAudioPCMBuffer *buffer, AVAudioTime *when) {
                [weak take:buffer];
            }];
        [_engine prepare];
        if (![_engine startAndReturnError:&error])
            return [self textMode:@"Microphone didn't start — type below and press Return"];
    } @catch (NSException *exception) {
        return [self textMode:@"Microphone didn't start — type below and press Return"];
    }
    _listening = YES;
    [self begin];
}

- (void)take:(AVAudioPCMBuffer *)buffer {
    @synchronized(_held) {
        if (_request) [_request appendAudioPCMBuffer:buffer];
        else [_held addObject:buffer];
    }
}

- (void)feed:(SFSpeechAudioBufferRecognitionRequest *)request {
    @synchronized(_held) {
        [_request endAudio];
        _request = request;
        if (!request) return;
        for (AVAudioPCMBuffer *buffer in _held) [request appendAudioPCMBuffer:buffer];
        [_held removeAllObjects];
    }
}

- (void)forget {
    @synchronized(_held) {
        [_held removeAllObjects];
    }
}

- (void)silence {
    [self drop];
    if (!_listening) return;
    _listening = NO;
    [_engine stop];
    [_engine.inputNode removeTapOnBus:0];
    [self forget];
}

- (void)drop {
    _round++;
    [_pause invalidate];
    _pause = nil;
    _finishing = NO;
    [self feed:nil];
    [_task cancel];
    _task = nil;
    _heard = @"";
}

- (void)begin {
    [self drop];
    [self render];
    if (!_listening) return;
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
    [self feed:request];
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
    [self feed:nil];
    [self after:kFinish do:@selector(send)];
}

- (void)recover:(NSError *)error {
    if (_heard.length) return [self send];
    if (NSProcessInfo.processInfo.systemUptime - _began > 10) _failures = 0;
    if (error.code != kNoSpeech && ++_failures >= kMaxFailures)
        return [self textMode:@"Speech recognition failed — type below and press Return"];
    NSUInteger round = _round;
    [self feed:nil];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 2), dispatch_get_main_queue(), ^{
        if (round == self->_round) [self begin];
    });
}

- (void)send {
    NSString *text = [_heard stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (text.length) emit(@"say", text);
    [self begin];
}

- (void)submitEntry {
    NSString *text = [_entry.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!text.length) return;
    emit(@"say", text);
    _entry.stringValue = @"";
    _status = text;
    [_panel makeFirstResponder:_entry];
    [self render];
}

- (void)toggle {
    if (_waiting.length || _textMode) return;
    if (_listening) {
        [self send];
        [self silence];
    } else {
        [self listen];
    }
    [self render];
}

- (void)stop {
    [self forget];
    [self begin];
    emit(@"stop", nil);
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
    if (!data.length) {
        [self silence];
        exit(0);
    }
    [_input appendData:data];
    NSData *newline = [NSData dataWithBytes:"\n" length:1];
    for (;;) {
        NSRange end = [_input rangeOfData:newline options:0 range:NSMakeRange(0, _input.length)];
        if (end.location == NSNotFound) break;
        NSDictionary *state = [NSJSONSerialization
            JSONObjectWithData:[_input subdataWithRange:NSMakeRange(0, end.location)] options:0 error:NULL];
        [_input replaceBytesInRange:NSMakeRange(0, NSMaxRange(end)) withBytes:NULL length:0];
        if (![state isKindOfClass:NSDictionary.class]) continue;
        _working = [state[@"working"] boolValue];
        _status = [state[@"text"] isKindOfClass:NSString.class] ? state[@"text"] : @"";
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
            NSString *name = @(language);
            if (!name.length) name = NSLocale.preferredLanguages.firstObject ?: @"en-US";
            SFSpeechRecognizer *recognizer =
                [[SFSpeechRecognizer alloc] initWithLocale:[NSLocale localeWithLocaleIdentifier:name]];
            if (!recognizer)
                return refuse([NSString stringWithFormat:@"macOS can't recognize speech in %@.", name]);
            [NSApplication sharedApplication];
            NSApp.activationPolicy = NSApplicationActivationPolicyAccessory;
            Skydive *skydive = [[Skydive alloc] initWithRecognizer:recognizer];
            NSFileHandle.fileHandleWithStandardInput.readabilityHandler = ^(NSFileHandle *handle) {
                NSData *data = handle.availableData;
                if (!data.length) handle.readabilityHandler = nil;
                dispatch_async(dispatch_get_main_queue(), ^{ [skydive receive:data]; });
            };
            [skydive authorize];
            [NSApp run];
            return 0;
        }
        return refuse(@"Skydive needs macOS 14 or later.");
    }
}
