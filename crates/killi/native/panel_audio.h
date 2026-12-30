#import <AVFoundation/AVFoundation.h>
#import <Speech/Speech.h>

static const NSUInteger kBufferLimit = 128;

API_AVAILABLE(macos(14.0))
@interface PanelMicrophone : NSObject
- (NSString *)start;
- (void)feed:(SFSpeechAudioBufferRecognitionRequest *)request;
- (void)stop;
@property (readonly) AVAudioEngine *engine;
@end

@implementation PanelMicrophone {
    AVAudioInputNode *_tap;
    SFSpeechAudioBufferRecognitionRequest *_request;
    NSMutableArray<AVAudioPCMBuffer *> *_held;
}

- (NSString *)start {
    _held = [NSMutableArray array];
    @try {
        _engine = [AVAudioEngine new];
        AVAudioInputNode *input = _engine.inputNode;
        AVAudioFormat *hardware = [input inputFormatForBus:0];
        if (hardware.sampleRate <= 0 || !hardware.channelCount)
            return @"Connect a microphone and select Audio to retry.";
        AVAudioFormat *format = [input outputFormatForBus:0];
        __weak PanelMicrophone *weak = self;
        [input installTapOnBus:0 bufferSize:1024 format:format
            block:^(AVAudioPCMBuffer *buffer, __unused AVAudioTime *when) {
                [weak take:buffer];
            }];
        _tap = input;
        [_engine prepare];
        if ([_engine startAndReturnError:NULL]) return nil;
    } @catch (NSException *exception) {
    }
    return @"Microphone couldn't start. Select Audio to retry.";
}

- (void)take:(AVAudioPCMBuffer *)buffer {
    @synchronized(self) {
        if (_request) [_request appendAudioPCMBuffer:buffer];
        else if (_held && _held.count < kBufferLimit) [_held addObject:[buffer copy]];
    }
}

- (void)feed:(SFSpeechAudioBufferRecognitionRequest *)request {
    @synchronized(self) {
        [_request endAudio];
        _request = request;
        if (!request) return;
        for (AVAudioPCMBuffer *buffer in _held) [request appendAudioPCMBuffer:buffer];
        [_held removeAllObjects];
    }
}

- (void)stop {
    @synchronized(self) {
        _held = nil;
        [_request endAudio];
        _request = nil;
    }
    [_engine stop];
    [_tap removeTapOnBus:0];
    _tap = nil;
    _engine = nil;
}

@end
