// Post scroll, move and drag events to one process (CGEventPostToPid), which leaves the real
// cursor alone. Usage: post <pid>. Events go to the middle of that process's first window.
// AppKit gives events posted this way no window; perry-ui-macos finds its window under them.
#include <ApplicationServices/ApplicationServices.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static void post(pid_t pid, CGEventRef e) {
  CGEventPostToPid(pid, e);
  CFRelease(e);
  usleep(60000);
}

static CGEventRef mouse(CGEventType type, CGPoint at, double dx, double dy) {
  CGEventRef e = CGEventCreateMouseEvent(NULL, type, at, kCGMouseButtonLeft);
  CGEventSetIntegerValueField(e, kCGMouseEventDeltaX, (int64_t)dx);
  CGEventSetIntegerValueField(e, kCGMouseEventDeltaY, (int64_t)dy);
  return e;
}

static CGEventRef scroll(CGScrollEventUnit unit, int32_t lines_or_points, CGPoint at) {
  CGEventRef e = CGEventCreateScrollWheelEvent(NULL, unit, 1, lines_or_points);
  CGEventSetLocation(e, at);
  return e;
}

int main(int argc, char **argv) {
  if (argc < 2) { fprintf(stderr, "usage: post <pid>\n"); return 2; }
  pid_t pid = (pid_t)atoi(argv[1]);
  CGRect bounds = CGRectNull;
  for (int tries = 0; tries < 50 && CGRectIsNull(bounds); tries++) {
    CFArrayRef list = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID);
    for (CFIndex i = 0; list && i < CFArrayGetCount(list); i++) {
      CFDictionaryRef w = CFArrayGetValueAtIndex(list, i);
      int owner = 0;
      CFNumberGetValue(CFDictionaryGetValue(w, kCGWindowOwnerPID), kCFNumberIntType, &owner);
      if (owner != pid) continue;
      CGRectMakeWithDictionaryRepresentation(CFDictionaryGetValue(w, kCGWindowBounds), &bounds);
      break;
    }
    if (list) CFRelease(list);
    if (CGRectIsNull(bounds)) usleep(100000);
  }
  if (CGRectIsNull(bounds)) { fprintf(stderr, "post: no window of %d\n", pid); return 1; }
  CGPoint mid = CGPointMake(CGRectGetMidX(bounds), CGRectGetMidY(bounds) + 14);
  CGPoint out = CGPointMake(CGRectGetMaxX(bounds) + 60, CGRectGetMidY(bounds));
  // a precise (trackpad) scroll of 30 points down, then 2 lines of a wheel up
  post(pid, scroll(kCGScrollEventUnitPixel, -30, mid));
  post(pid, scroll(kCGScrollEventUnitLine, 2, mid));
  // a move by (5, -3)
  post(pid, mouse(kCGEventMouseMoved, mid, 5, -3));
  // a drag that leaves the window and ends outside it
  post(pid, mouse(kCGEventLeftMouseDown, mid, 0, 0));
  post(pid, mouse(kCGEventLeftMouseDragged, out, 40, 0));
  post(pid, mouse(kCGEventLeftMouseUp, out, 0, 0));
  return 0;
}
