// Persistent pointer transport. Never redirect an action to a different window.
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <X11/Xutil.h>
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

// Window manager decorations can be ancestors of the client window.
static Window top_level(Display *display, Window root, Window window) {
    while (window != None && window != root) {
        Window queried_root, parent, *children = NULL;
        unsigned int count;
        if (!XQueryTree(display, window, &queried_root, &parent, &children, &count)) return None;
        if (children) XFree(children);
        if (parent == root) return window;
        window = parent;
    }
    return None;
}

static bool under_pointer(Display *display, Window root, Window window) {
    Window pointer_root, child;
    int root_x, root_y, window_x, window_y;
    unsigned int mask;
    Window expected = top_level(display, root, window);
    return expected != None &&
           XQueryPointer(display, root, &pointer_root, &child, &root_x, &root_y,
                         &window_x, &window_y, &mask) && child == expected;
}

static unsigned char color(unsigned long pixel, unsigned long mask) {
    unsigned long unit = mask & (0UL - mask);
    return (unsigned char)(((pixel & mask) / unit) * 255 / (mask / unit));
}

static void image_rgb(XImage *image, unsigned char *rgb) {
    bool byte_channels = image->bits_per_pixel == 32 &&
                         image->red_mask == 0xff0000 && image->green_mask == 0xff00 &&
                         image->blue_mask == 0xff;
    int red = image->byte_order == LSBFirst ? 2 : 1;
    int green = image->byte_order == LSBFirst ? 1 : 2;
    int blue = image->byte_order == LSBFirst ? 0 : 3;
    for (int y = 0; y < image->height; ++y) {
        const unsigned char *pixel = (unsigned char *)image->data + (size_t)y * image->bytes_per_line;
        for (int x = 0; x < image->width; ++x) {
            if (byte_channels) {
                *rgb++ = pixel[red];
                *rgb++ = pixel[green];
                *rgb++ = pixel[blue];
                pixel += 4;
            } else {
                unsigned long value = XGetPixel(image, x, y);
                *rgb++ = color(value, image->red_mask);
                *rgb++ = color(value, image->green_mask);
                *rgb++ = color(value, image->blue_mask);
            }
        }
    }
}

static int capture_loop(Display *display, Window root, Atom active) {
    char line[64];
    while (fgets(line, sizeof(line), stdin)) {
        unsigned long window;
        XWindowAttributes bounds;
        XImage *image = NULL;
        if (sscanf(line, "%lx", &window) == 1 && active_window(display, root, active) == window &&
            XGetWindowAttributes(display, window, &bounds) && bounds.map_state == IsViewable) {
            image = XGetImage(display, window, 0, 0, bounds.width, bounds.height, AllPlanes, ZPixmap);
        }
        if (!image || !image->red_mask || !image->green_mask || !image->blue_mask ||
            active_window(display, root, active) != window) {
            if (image) XDestroyImage(image);
            puts("unavailable");
            fflush(stdout);
            continue;
        }
        size_t length = (size_t)image->width * image->height * 3;
        unsigned char *rgb = malloc(length);
        if (!rgb) {
            XDestroyImage(image);
            return 4;
        }
        image_rgb(image, rgb);
        printf("%d %d\n", image->width, image->height);
        fwrite(rgb, 1, length, stdout);
        fflush(stdout);
        free(rgb);
        XDestroyImage(image);
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    Display *display = XOpenDisplay(NULL);
    if (!display) return 3;
    XSetErrorHandler(ignore_window_error);
    Window root = DefaultRootWindow(display);
    Atom active = XInternAtom(display, "_NET_ACTIVE_WINDOW", False);
    if (!strcmp(argv[1], "--capture")) {
        int status = capture_loop(display, root, active);
        XCloseDisplay(display);
        return status;
    }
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
        } else if (!strcmp(operation, "foreground")) {
            puts(under_pointer(display, root, window) ? "sent" : "pointer-outside");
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
                else {
                    Window pointer_root, pointer_child;
                    int root_x, root_y, actual_x, actual_y;
                    unsigned int modifiers;
                    int consecutive = 0;
                    Window expected = top_level(display, root, window);
                    for (int attempt = 0; attempt < 70 && consecutive < 3; ++attempt) {
                        if (access(argv[1], F_OK) == 0) break;
                        bool on_target = expected != None &&
                            active_window(display, root, active) == window &&
                            XQueryPointer(display, root, &pointer_root, &pointer_child, &root_x,
                                          &root_y, &actual_x, &actual_y, &modifiers) &&
                            pointer_child == expected &&
                            abs(root_x-screen_x) <= 2 && abs(root_y-screen_y) <= 2;
                        consecutive = on_target ? consecutive + 1 : 0;
                        if (consecutive < 3) usleep(10000);
                    }
                    if (consecutive < 3) {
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
