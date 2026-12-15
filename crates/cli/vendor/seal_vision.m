// Vision-based OCR bridge for `quiet ocr` on macOS: the system framework does
// accurate Chinese recognition with no bundled model and no network.
// Returns a JSON array of {"text":..., "x":..., "y":..., "w":..., "h":..., "conf":...}
// normalized to the image size (x/y top-left origin, 0..1). Caller frees with seal_vision_free.
#import <Foundation/Foundation.h>
#import <Vision/Vision.h>
#import <AppKit/AppKit.h>

const char *seal_vision_ocr(const char *path, double min_conf) {
    @autoreleasepool {
        NSString *nsPath = [NSString stringWithUTF8String:path];
        NSImage *image = [[NSImage alloc] initWithContentsOfFile:nsPath];
        if (!image) return strdup("[]");
        CGImageRef cg = [image CGImageForProposedRect:NULL context:NULL hints:NULL];
        if (!cg) return strdup("[]");

        VNRecognizeTextRequest *req = [[VNRecognizeTextRequest alloc] init];
        req.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        req.usesLanguageCorrection = YES;
        req.recognitionLanguages = @[@"zh-Hans", @"en-US"];

        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:cg options:@{}];
        NSError *err = nil;
        if (![handler performRequests:@[req] error:&err]) {
            return strdup("[]");
        }

        NSMutableArray *out = [NSMutableArray array];
        for (VNRecognizedTextObservation *obs in req.results) {
            VNRecognizedText *cand = [[obs topCandidates:1] firstObject];
            if (!cand || cand.confidence < min_conf) continue;
            CGRect b = obs.boundingBox;
            // Vision origin is bottom-left; convert to top-left.
            double x = b.origin.x;
            double y = 1.0 - b.origin.y - b.size.height;
            [out addObject:@{
                @"text": cand.string,
                @"x": @(x), @"y": @(y), @"w": @(b.size.width), @"h": @(b.size.height),
                @"conf": @(cand.confidence)
            }];
        }
        NSData *data = [NSJSONSerialization dataWithJSONObject:out options:0 error:nil];
        NSString *json = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        return strdup([json UTF8String]);
    }
}

void seal_vision_free(const char *ptr) {
    if (ptr) free((void *)ptr);
}
