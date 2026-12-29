// page_probe FOLDER   shows a page of WebKit's in a plain window, without Neu Edit, and takes two
// pictures of it: screen.png, of the screen, and own.png, WebKit's own. See page_probe.py.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

// The box is a color only, which macOS paints itself. The others are drawn by WebKit.
static NSString *const PAGE =
    @"<!DOCTYPE html><meta charset='utf-8'><style>body{margin:0;background:#00f}"
     "div,svg,img{position:fixed;top:25%;width:20%;height:50%}</style>"
     "<div style='left:10%;background:#f00'></div>"
     "<svg style='left:40%'><rect width='100%' height='100%' fill='#0f0'/></svg>"
     "<img style='left:70%' src=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 9 9' "
     "preserveAspectRatio='none'%3E%3Crect width='9' height='9' fill='%23ff0'/%3E%3C/svg%3E\">";

static void after(double seconds, dispatch_block_t what) {
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(seconds * NSEC_PER_SEC)), dispatch_get_main_queue(), what);
}

static void look(NSWindow *window, WKWebView *page, NSString *folder) {
  NSRect at = [window convertRectToScreen:page.frame];
  double top = NSMaxY(NSScreen.screens[0].frame) - NSMaxY(at);
  NSString *place = [NSString stringWithFormat:@"%.0f,%.0f,%.0f,%.0f", at.origin.x, top, at.size.width, at.size.height];
  NSTask *task = [NSTask launchedTaskWithLaunchPath:@"/usr/sbin/screencapture"
                                          arguments:@[@"-x", @"-R", place, [folder stringByAppendingPathComponent:@"screen.png"]]];
  [task waitUntilExit];
  [page takeSnapshotWithConfiguration:nil completionHandler:^(NSImage *image, NSError *error) {
    if (!image) { fprintf(stderr, "no picture: %s\n", error.description.UTF8String); exit(1); }
    NSData *png = [[NSBitmapImageRep imageRepWithData:image.TIFFRepresentation] representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    exit([png writeToFile:[folder stringByAppendingPathComponent:@"own.png"] atomically:YES] ? 0 : 1); }];
}

int main(int count, char **words) { @autoreleasepool {
  if (count != 2) { fprintf(stderr, "usage: page_probe FOLDER\n"); return 2; }
  NSString *folder = @(words[1]);
  [NSApplication sharedApplication];
  [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(200, 200, 600, 400) styleMask:NSWindowStyleMaskTitled
                                                   backing:NSBackingStoreBuffered defer:NO];
  WKWebView *page = [[WKWebView alloc] initWithFrame:NSMakeRect(0, 0, 600, 400)];
  [window.contentView addSubview:page];
  after(0.5, ^{ [window makeKeyAndOrderFront:nil]; [NSApp activateIgnoringOtherApps:YES]; [page loadHTMLString:PAGE baseURL:nil]; });
  after(12, ^{ look(window, page, folder); });
  after(45, ^{ fprintf(stderr, "no answer\n"); exit(1); });
  [NSApp run];
  return 0; } }
