// Keep winit's application delegate. AppKit sends the initial document event
// between willFinishLaunching and didFinishLaunching, before the first frame.
#import <AppKit/AppKit.h>
#import <CoreServices/CoreServices.h>
#include <stdbool.h>

typedef bool (*Receive)(const unsigned char *bytes, size_t length);
static Receive receive;

@interface VeltoFinder : NSObject
@end

@implementation VeltoFinder

+ (void)willLaunch:(NSNotification *)notification {
    NSAppleEventManager *events = NSAppleEventManager.sharedAppleEventManager;
    [events setEventHandler:self andSelector:@selector(open:reply:)
              forEventClass:kCoreEventClass andEventID:kAEOpenDocuments];
    [events setEventHandler:self andSelector:@selector(reopen:reply:)
              forEventClass:kCoreEventClass andEventID:kAEReopenApplication];
}

+ (void)reopen:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply {
    [NSApp unhide:nil];
    receive(NULL, 0);
}

+ (BOOL)enqueue:(NSAppleEventDescriptor *)item {
    NSURL *url = item.fileURLValue;
    if (!url.isFileURL || url.hasDirectoryPath || url.query || url.fragment ||
        url.user || url.password || url.port ||
        (url.host.length && [url.host caseInsensitiveCompare:@"localhost"] != NSOrderedSame)) {
        return NO;
    }
    // Preserve the decoded path, including literal percent signs. Pass an
    // explicit length so an embedded NUL cannot truncate the selection.
    NSData *path = [url.path dataUsingEncoding:NSUTF8StringEncoding];
    return path.length && receive(path.bytes, path.length);
}

+ (void)open:(NSAppleEventDescriptor *)event reply:(NSAppleEventDescriptor *)reply {
    NSAppleEventDescriptor *files = [event paramDescriptorForKeyword:keyDirectObject];
    BOOL accepted = NO;
    if (files.descriptorType == typeAEList) {
        accepted = files.numberOfItems > 0;
        for (NSInteger i = 1; i <= files.numberOfItems; ++i) {
            if (![self enqueue:[files descriptorAtIndex:i]]) {
                accepted = NO;
            }
        }
    } else {
        accepted = [self enqueue:files];
    }
    if (!accepted) {
        [reply setParamDescriptor:[NSAppleEventDescriptor descriptorWithInt32:errAEWrongDataType]
                       forKeyword:keyErrorNumber];
    }
}
@end

void velto_install_finder(Receive callback) {
    @autoreleasepool {
        if (![NSBundle.mainBundle.bundleIdentifier isEqualToString:@"org.velto.desktop"]) {
            return;
        }
        receive = callback;
        [NSNotificationCenter.defaultCenter addObserver:VeltoFinder.class
                                               selector:@selector(willLaunch:)
                                                   name:NSApplicationWillFinishLaunchingNotification
                                                 object:nil];
    }
}
