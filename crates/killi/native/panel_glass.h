#import <AppKit/AppKit.h>

static const CGFloat kPanelRadius = 22;

static NSColor *PanelTint(NSAppearance *appearance) {
    BOOL dark = [[appearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]]
        isEqualToString:NSAppearanceNameDarkAqua];
    return dark ? [NSColor colorWithWhite:0 alpha:0.45] : [NSColor colorWithWhite:1 alpha:0.45];
}

@interface PanelBackdrop : NSView
@end

@implementation PanelBackdrop
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    self.layer.backgroundColor = PanelTint(self.effectiveAppearance).CGColor;
}
@end

static NSImage *PanelMask(NSSize size) {
    NSImage *image = [NSImage imageWithSize:size flipped:NO drawingHandler:^BOOL(NSRect rect) {
        [[NSColor blackColor] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:rect xRadius:kPanelRadius yRadius:kPanelRadius] fill];
        return YES;
    }];
    image.capInsets = NSEdgeInsetsMake(kPanelRadius, kPanelRadius, kPanelRadius, kPanelRadius);
    return image;
}

static NSView *PanelGlass(NSView *content, NSRect frame) {
    Class glassClass = NSClassFromString(@"NSGlassEffectView");
    if (!glassClass) return nil;
    id glass = [[glassClass alloc] initWithFrame:frame];
    if (![glass respondsToSelector:@selector(setStyle:)] ||
        ![glass respondsToSelector:@selector(setCornerRadius:)] ||
        ![glass respondsToSelector:@selector(setContentView:)]) return nil;
    [glass setValue:@0 forKey:@"style"];
    [glass setValue:@(kPanelRadius) forKey:@"cornerRadius"];
    [glass setValue:content forKey:@"contentView"];
    return glass;
}

static NSView *PanelBackdropView(NSWindow *panel, NSRect frame) {
    PanelBackdrop *content = [[PanelBackdrop alloc] initWithFrame:frame];
    content.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    content.wantsLayer = YES;
    content.layer.cornerRadius = kPanelRadius;
    content.layer.masksToBounds = YES;
    content.layer.backgroundColor = PanelTint(panel.effectiveAppearance).CGColor;
    NSView *glass = PanelGlass(content, frame);
    if (glass) {
        panel.contentView = glass;
        return content;
    }
    NSVisualEffectView *back = [[NSVisualEffectView alloc] initWithFrame:frame];
    back.material = NSVisualEffectMaterialHUDWindow;
    back.state = NSVisualEffectStateActive;
    back.maskImage = PanelMask(frame.size);
    [back addSubview:content];
    panel.contentView = back;
    return content;
}
