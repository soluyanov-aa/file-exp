// Feed AVFoundation only the ranges it asks for, without a file or HTTP server.
#import <AVFoundation/AVFoundation.h>

typedef bool (*ReadRange)(void *, uint64_t, uint8_t *, size_t);

@interface FileExpVideoSource : NSObject <AVAssetResourceLoaderDelegate>
@property(nonatomic) int64_t length;
@property(nonatomic, copy) NSString *type;
@property(nonatomic, strong) dispatch_queue_t queue;
@property(nonatomic) ReadRange readRange;
@property(nonatomic) void *context;
@end

@implementation FileExpVideoSource
- (BOOL)resourceLoader:(AVAssetResourceLoader *)loader
    shouldWaitForLoadingOfRequestedResource:(AVAssetResourceLoadingRequest *)request {
    if (!_context || ![request.request.URL.scheme isEqual:@"fileexp-video"]) return NO;
    AVAssetResourceLoadingContentInformationRequest *info = request.contentInformationRequest;
    if (@available(macOS 10.13.2, *)) {
        if (info.allowedContentTypes.count && ![info.allowedContentTypes containsObject:_type])
            return NO;
    }
    info.contentType = _type;
    info.contentLength = _length;
    info.byteRangeAccessSupported = YES;
    AVAssetResourceLoadingDataRequest *data = request.dataRequest;
    if (!data) {
        [request finishLoading];
        return YES;
    }
    int64_t start = data.requestedOffset;
    if (start < 0 || start > _length || data.requestedLength < 0) return NO;
    int64_t end = data.requestsAllDataToEndOfResource ? _length :
        start + MIN(_length - start, data.requestedLength);
    [self supply:request until:end];
    return YES;
}

// Yield between chunks to process seeks and cancellations on this same queue.
- (void)supply:(AVAssetResourceLoadingRequest *)request until:(int64_t)end {
    if (!_context || request.cancelled || request.finished) return;
    AVAssetResourceLoadingDataRequest *data = request.dataRequest;
    int64_t offset = data.currentOffset;
    if (offset >= end) {
        [request finishLoading];
        return;
    }
    size_t count = MIN(end - offset, 128 * 1024);
    NSMutableData *chunk = [NSMutableData dataWithLength:count];
    if (!_readRange(_context, offset, chunk.mutableBytes, count)) {
        [request finishLoadingWithError:[NSError errorWithDomain:NSCocoaErrorDomain
            code:NSFileReadUnknownError userInfo:nil]];
        return;
    }
    if (request.cancelled) return;
    [data respondWithData:chunk];
    dispatch_async(_queue, ^{ [self supply:request until:end]; });
}
@end

// The Rust context is borrowed only for this call. No callback can still be
// reading it once the final dispatch_sync on the delegate queue has completed.
CGImageRef FileExpFirstFrame(int64_t length, bool mov, uint32_t side,
                            ReadRange readRange, void *context) CF_RETURNS_RETAINED {
    @autoreleasepool {
        FileExpVideoSource *source = [FileExpVideoSource new];
        source.queue = dispatch_queue_create("local.fileexp.frame", DISPATCH_QUEUE_SERIAL);
        source.length = length;
        source.type = mov ? @"com.apple.quicktime-movie" : @"public.mpeg-4";
        source.readRange = readRange;
        source.context = context;
        NSString *url = [NSString stringWithFormat:@"fileexp-video://device/%@.%@",
            NSUUID.UUID.UUIDString, mov ? @"mov" : @"mp4"];
        NSDictionary *options = @{AVURLAssetReferenceRestrictionsKey: @(AVAssetReferenceRestrictionForbidAll)};
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL URLWithString:url] options:options];
        [asset.resourceLoader setDelegate:source queue:source.queue];
        AVAssetImageGenerator *generator = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
        generator.maximumSize = CGSizeMake(side, side);
        generator.appliesPreferredTrackTransform = YES;
        generator.requestedTimeToleranceBefore = kCMTimeZero;
        generator.requestedTimeToleranceAfter = kCMTimeZero;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block id frame = nil;
        [generator generateCGImagesAsynchronouslyForTimes:@[[NSValue valueWithCMTime:kCMTimeZero]]
            completionHandler:^(CMTime requested, CGImageRef image, CMTime actual,
                                AVAssetImageGeneratorResult result, NSError *error) {
                (void)requested; (void)actual; (void)error;
                if (result == AVAssetImageGeneratorSucceeded) frame = (__bridge id)image;
                dispatch_semaphore_signal(done);
            }];
        long expired = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC));
        dispatch_sync(source.queue, ^{ source.context = NULL; });
        [generator cancelAllCGImageGeneration];
        [asset cancelLoading];
        return expired || !frame ? NULL : CGImageRetain((__bridge CGImageRef)frame);
    }
}
