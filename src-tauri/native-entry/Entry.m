#import <InputMethodKit/InputMethodKit.h>
#import <Cocoa/Cocoa.h>
#import <libproc.h>
#import <sys/socket.h>
#import <sys/stat.h>
#import <sys/file.h>
#import <sys/un.h>
#import <unistd.h>

@interface Focus : NSObject
@property(strong) id<IMKTextInput> client;
@property NSRange selection;
- (BOOL)capture;
- (BOOL)current;
- (BOOL)activeSession;
- (BOOL)held;
@end

#ifdef FIXTURE
#import "Fixture.m"
#else
#import "Focus.m"
#endif

static uint64_t now(void) { return clock_gettime_nsec_np(CLOCK_MONOTONIC); }

static BOOL valid(Focus *target) {
    id<IMKTextInput> client = target.client;
    if (!client || target.selection.location >= NSNotFound ||
        target.selection.length > (NSUInteger)NSNotFound - target.selection.location ||
        !client.supportsUnicode || !target.current) return NO;
    NSRange marked = client.markedRange;
    return marked.location == NSNotFound && marked.length == 0 &&
        NSEqualRanges(client.selectedRange, target.selection) && target.activeSession;
}

// Only the worker owns the stream. The main thread owns the IMK and AX objects.
static BOOL readAll(int fd, void *bytes, size_t size) {
    return recv(fd, bytes, size, MSG_WAITALL) == (ssize_t)size;
}

static void exchange(int fd, NSString *expected) {
    uid_t uid;
    gid_t gid;
    pid_t pid;
    socklen_t len = sizeof(pid);
    char path[PROC_PIDPATHINFO_MAXSIZE];
    int yes = 1;
    struct timeval timeout = {1, 0};
    if (getpeereid(fd, &uid, &gid) || uid != geteuid() ||
        getsockopt(fd, SOL_LOCAL, LOCAL_PEERPID, &pid, &len) || pid <= 0 ||
        proc_pidpath(pid, path, sizeof(path)) <= 0 || strcmp(path, expected.fileSystemRepresentation) ||
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, sizeof(yes)) ||
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout))) return;
    char version[2];
    if (!readAll(fd, version, 2) || memcmp(version, "D1", 2)) return;

    __block Focus *target;
    __block BOOL ready = NO;
    uint64_t expiry = now() + 120 * NSEC_PER_SEC;
    dispatch_sync(dispatch_get_main_queue(), ^{
        @try {
            target = [Focus new];
            if ([target capture]) {
                target.selection = target.client.selectedRange;
                ready = valid(target);
            }
        } @catch (NSException *exception) {}
    });
    @try {
        timeout.tv_sec = 120;
        if (!ready || setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout)) ||
            send(fd, "\1", 1, 0) != 1) return;
        uint64_t deadline;
        uint32_t size;
        if (!readAll(fd, &deadline, sizeof(deadline))) return;
        deadline = MIN(expiry, ntohll(deadline));
        if (deadline > now() + 300 * NSEC_PER_MSEC) return;
        timeout.tv_sec = 1;
        if (setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout)) ||
            !readAll(fd, &size, sizeof(size))) return;
        size = ntohl(size);
        if (!size || size > 65536 || now() >= deadline) return;
        __block BOOL held = YES;
        uint64_t release = MIN(deadline, now() + 100 * NSEC_PER_MSEC);
        do {
            dispatch_sync(dispatch_get_main_queue(), ^{ held = target.held; });
            if (held) usleep(5000);
        } while (held && now() < release);
        if (held) return;
        __block BOOL allowed = NO;
        dispatch_sync(dispatch_get_main_queue(), ^{
            @try {
                allowed = valid(target) && !target.held && now() < deadline;
            } @catch (NSException *exception) {}
        });
        if (!allowed || send(fd, "\1", 1, 0) != 1) return;
        NSMutableData *data = [NSMutableData dataWithLength:size];
        if (!readAll(fd, data.mutableBytes, size)) return;
        NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        if (!text.length || ![[text dataUsingEncoding:NSUTF8StringEncoding] isEqual:data]) return;
        for (NSUInteger i = 0; i < text.length; ++i) {
            unichar c = [text characterAtIndex:i];
            if ((c < 32 && c != '\n') || (c >= 127 && c <= 159)) return;
        }
        __block BOOL issued = NO;
        dispatch_sync(dispatch_get_main_queue(), ^{
            @try {
                if (valid(target) && !target.held && now() < deadline) {
                    [target.client insertText:text replacementRange:NSMakeRange(NSNotFound, 0)];
                    issued = YES; // IMK has no receipt for the actual edit.
                }
            } @catch (NSException *exception) { /* uncertain, never repeat */ }
        });
        if (issued) send(fd, "\1", 1, 0);
    } @finally {
        dispatch_sync(dispatch_get_main_queue(), ^{ target = nil; });
    }
}

static BOOL listenPrivate(NSString *directory, NSString *expected) {
    struct stat st;
    struct sockaddr_un address = {.sun_family = AF_UNIX};
    NSString *name = [directory stringByAppendingPathComponent:@"entry.sock"];
    if (lstat(directory.fileSystemRepresentation, &st) || !S_ISDIR(st.st_mode) ||
        st.st_uid != geteuid() || (st.st_mode & 077) || !expected.isAbsolutePath ||
        ![name getFileSystemRepresentation:address.sun_path maxLength:sizeof(address.sun_path)]) return NO;
    // Retain the lock for the lifetime of this process, including across IMK sessions.
    NSString *lock = [directory stringByAppendingPathComponent:@"entry.lock"];
    int owner = open(lock.fileSystemRepresentation, O_CREAT | O_RDWR | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (owner < 0 || flock(owner, LOCK_EX | LOCK_NB)) return NO;
    if (!lstat(address.sun_path, &st) &&
        (!S_ISSOCK(st.st_mode) || st.st_uid != geteuid() || unlink(address.sun_path))) return NO;
    int listener = socket(AF_UNIX, SOCK_STREAM, 0);
    if (listener < 0 || bind(listener, (struct sockaddr *)&address, sizeof(address)) ||
        listen(listener, 4)) return NO;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        for (;;) @autoreleasepool {
            int fd = accept(listener, NULL, NULL);
            if (fd < 0) return;
            exchange(fd, expected);
            close(fd);
        }
    });
    return YES;
}

int main(int argc, char **argv) {
    @autoreleasepool {
        [NSApplication sharedApplication];
#ifdef FIXTURE
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        if (argc != 3 || !listenPrivate(@(argv[1]), @(argv[2]))) return 1;
#else
        NSBundle *bundle = NSBundle.mainBundle;
        IMKServer * __attribute__((objc_precise_lifetime)) server =
            [[IMKServer alloc] initWithName:[bundle objectForInfoDictionaryKey:@"InputMethodConnectionName"]
                           bundleIdentifier:bundle.bundleIdentifier];
        NSString *directory = [NSHomeDirectory() stringByAppendingPathComponent:@".dictation-native"];
        if (!server || !listenPrivate(directory, [bundle objectForInfoDictionaryKey:@"DictationExecutable"])) return 1;
#endif
        [NSApp run];
    }
}
