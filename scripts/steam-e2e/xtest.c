// Persistent pointer transport. Never redirect an action to a different window.
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <X11/keysym.h>
#include <X11/extensions/XTest.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static Window active_window(Display *display, Window root, Atom active) {
    Atom actual;
    int format;
    unsigned long count, remaining;
    unsigned char *data = NULL;
    Window window = None;
    if (XGetWindowProperty(display, root, active, 0, 1, False, XA_WINDOW,
                           &actual, &format, &count, &remaining, &data) == Success &&
        actual == XA_WINDOW && format == 32 && count == 1 && data) {
        window = *(unsigned long *)data;
    }
    if (data) XFree(data);
    return window;
}

static int ignore_window_error(Display *display, XErrorEvent *error) {
    (void)display;
    (void)error;
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    Display *display = XOpenDisplay(NULL);
    if (!display) return 3;
    XSetErrorHandler(ignore_window_error);
    Window root = DefaultRootWindow(display);
    Atom active = XInternAtom(display, "_NET_ACTIVE_WINDOW", False);
    char line[128];
    while (fgets(line, sizeof(line), stdin)) {
        char operation[16], extra;
        unsigned long window;
        int x, y;
        if (access(argv[1], F_OK) == 0) {
            puts("stopped");
        } else if (sscanf(line, "%15s %lx %d %d %c", operation, &window, &x, &y, &extra) != 4) {
            puts("invalid");
        } else if (!strcmp(operation, "activate")) {
            XEvent event = {0};
            event.xclient.type = ClientMessage;
            event.xclient.display = display;
            event.xclient.window = window;
            event.xclient.message_type = active;
            event.xclient.format = 32;
            event.xclient.data.l[0] = 2;
            if (XSendEvent(display, root, False, SubstructureRedirectMask | SubstructureNotifyMask, &event)) {
                XSync(display, False);
                puts("sent");
            } else {
                puts("window-lost");
            }
        } else if (active_window(display, root, active) != window) {
            puts("focus-lost");
        } else if (!strcmp(operation, "click") || !strcmp(operation, "move")) {
            Window child;
            XWindowAttributes bounds;
            int screen_x, screen_y;
            if (!XGetWindowAttributes(display, window, &bounds) ||
                x < 0 || y < 0 || x >= bounds.width || y >= bounds.height ||
                !XTranslateCoordinates(display, window, root, x, y, &screen_x, &screen_y, &child)) {
                puts("window-lost");
            } else {
                XTestFakeMotionEvent(display, DefaultScreen(display), screen_x, screen_y, CurrentTime);
                XSync(display, False);
                if (access(argv[1], F_OK) == 0) puts("stopped");
                else if (active_window(display, root, active) != window) puts("focus-lost");
                else {
                    Window pointer_root, pointer_child;
                    int root_x, root_y, actual_x, actual_y;
                    unsigned int modifiers;
                    bool reached = false;
                    for (int attempt = 0; attempt < 25; ++attempt) {
                        if (active_window(display, root, active) != window ||
                            access(argv[1], F_OK) == 0) break;
                        if (XQueryPointer(display, window, &pointer_root, &pointer_child, &root_x,
                                          &root_y, &actual_x, &actual_y, &modifiers) &&
                            (abs(actual_x-x) <= 2 && abs(actual_y-y) <= 2)) {
                            reached = true;
                            break;
                        }
                        usleep(10000);
                    }
                    if (!reached) {
                        puts("pointer-did-not-reach-target");
                        fflush(stdout);
                        continue;
                    }
                    if (access(argv[1], F_OK) == 0 || active_window(display, root, active) != window) {
                        puts("focus-lost-or-stopped");
                        fflush(stdout);
                        continue;
                    }
                    if (!strcmp(operation, "click")) {
                        XTestFakeButtonEvent(display, 1, True, CurrentTime);
                        XTestFakeButtonEvent(display, 1, False, CurrentTime);
                        XSync(display, False);
                    }
                    puts("sent");
                }
            }
        } else if (!strcmp(operation, "escape")) {
            KeyCode key = XKeysymToKeycode(display, XK_Escape);
            if (!key || access(argv[1], F_OK) == 0) puts("stopped");
            else if (active_window(display, root, active) != window) puts("focus-lost");
            else {
                XTestFakeKeyEvent(display, key, True, CurrentTime);
                XTestFakeKeyEvent(display, key, False, CurrentTime);
                XSync(display, False);
                puts("sent");
            }
        } else {
            puts("invalid");
        }
        fflush(stdout);
    }
    XCloseDisplay(display);
    return 0;
}
