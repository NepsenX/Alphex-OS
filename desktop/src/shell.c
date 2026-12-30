#define _POSIX_C_SOURCE 200809L
#include "shell.h"
#include <SDL.h>
#include <SDL_ttf.h>
#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <sys/resource.h>
#include <sys/types.h>
#include <stdint.h>
#include "alphex/limits.h"
#include "alphex/point_projector.h"
#include "co_model_scene.h"
#define SHELL_TITLE "Alphex Desktop OS"
#define MAX_WINDOWS 12
#define MAX_TERMINAL_LINES 12
#define TERMINAL_LINE_LENGTH 160
#define EDITOR_CAPACITY 4096
#define SEARCH_CAPACITY 96
#define TASKBAR_HEIGHT 66
#define TOP_PANEL_HEIGHT 34
#define WINDOW_MIN_WIDTH 390
#define WINDOW_MIN_HEIGHT 260

typedef struct { Uint8 r, g, b, a; } Color;
typedef enum {
    APP_FILES = 0, APP_BROWSER, APP_TERMINAL, APP_SETTINGS, APP_MONITOR,
    APP_EDITOR, APP_CALCULATOR, APP_CALENDAR, APP_STORE, APP_COMODEL,
    APP_HELP, APP_ABOUT, APP_TRASH, APP_NETWORK, APP_COUNT
} AppId;
typedef struct {
    const char *name;
    const char *category;
    const char *glyph;
    const char *description;
    Color accent;
} AppInfo;
typedef struct {
    SDL_Rect rect;
    AppId app;
    int open;
    int minimized;
    int maximized;
    int dragging;
    int resizing;
    SDL_Rect restore_rect;
} AppWindow;
typedef struct {
    SDL_Window *window;
    SDL_Renderer *renderer;
    TTF_Font *font;
    TTF_Font *font_small;
    TTF_Font *font_bold;
    int width;
    int height;
    int running;
    int dark_theme;
    int show_start;
    int show_quick;
    int show_notifications;
    int show_power;
    int search_focus;
    int input_focus;
    int active_window;
    int top_window;
    int wifi_enabled;
    int bluetooth_enabled;
    int night_light;
    int volume;
    int brightness;
    int wallpaper;
    int fps;
    int frame_count;
    Uint64 fps_time;
    char search[SEARCH_CAPACITY];
    char browser_url[256];
    char editor_text[EDITOR_CAPACITY];
    size_t editor_length;
    char calculator[96];
    char terminal_lines[MAX_TERMINAL_LINES][TERMINAL_LINE_LENGTH];
    int terminal_line_count;
    char terminal_input[TERMINAL_LINE_LENGTH];
    size_t terminal_input_length;
    char file_path[96];
    int installed[APP_COUNT];
    AppWindow windows[MAX_WINDOWS];
} ShellState;

static const AppInfo APP_INFO[APP_COUNT] = {
    {"Files", "Productivity", "F", "Browse folders and local demo files", {61, 145, 255, 255}},
    {"Browser", "Internet", "W", "Open web links from the desktop", {33, 180, 155, 255}},
    {"Terminal", "System", ">_", "Run built-in Alphex shell commands", {25, 31, 45, 255}},
    {"Settings", "System", "S", "Personalize the desktop experience", {125, 112, 250, 255}},
    {"System Monitor", "System", "M", "Inspect runtime and resource targets", {24, 169, 137, 255}},
    {"Text Editor", "Productivity", "N", "Write and save a local note", {40, 133, 235, 255}},
    {"Calculator", "Accessories", "/", "Perform basic arithmetic", {222, 143, 48, 255}},
    {"Calendar", "Productivity", "C", "View the current date and time", {225, 86, 102, 255}},
    {"App Center", "System", "+", "Discover the built-in Alphex apps", {39, 162, 219, 255}},
    {"Co-Model", "Visualization", "O", "Explore the CPU-rendered 2D scene", {86, 112, 242, 255}},
    {"Help Center", "Help", "?", "Learn desktop controls and limitations", {30, 160, 190, 255}},
    {"About Alphex", "System", "A", "Version and system information", {86, 116, 157, 255}},
    {"Recycle Bin", "Utilities", "R", "Review deleted demo items", {135, 145, 160, 255}},
    {"Network", "System", "N", "View network preview controls", {27, 154, 178, 255}}
};
static const Color C_WHITE = {255, 255, 255, 255};

static Color theme_panel(const ShellState *s) { return s->dark_theme ? (Color){23, 33, 51, 248} : (Color){255, 255, 255, 248}; }
static Color theme_card(const ShellState *s) { return s->dark_theme ? (Color){31, 44, 65, 255} : (Color){246, 249, 253, 255}; }
static Color theme_text(const ShellState *s) { return s->dark_theme ? (Color){237, 243, 252, 255} : (Color){28, 39, 57, 255}; }
static Color theme_muted(const ShellState *s) { return s->dark_theme ? (Color){153, 169, 193, 255} : (Color){103, 119, 143, 255}; }
static Color theme_line(const ShellState *s) { return s->dark_theme ? (Color){58, 74, 100, 255} : (Color){222, 229, 239, 255}; }

static void set_color(SDL_Renderer *r, Color c) { SDL_SetRenderDrawColor(r, c.r, c.g, c.b, c.a); }
static void fill_rect(SDL_Renderer *r, SDL_Rect rect, Color c) { set_color(r, c); SDL_RenderFillRect(r, &rect); }
static void draw_rect(SDL_Renderer *r, SDL_Rect rect, Color c) { set_color(r, c); SDL_RenderDrawRect(r, &rect); }
static void line(SDL_Renderer *r, int x1, int y1, int x2, int y2, Color c) { set_color(r, c); SDL_RenderDrawLine(r, x1, y1, x2, y2); }

static void fill_round(SDL_Renderer *r, SDL_Rect rect, int radius, Color c) {
    int y;
    if (radius <= 0) { fill_rect(r, rect, c); return; }
    if (radius * 2 > rect.w) radius = rect.w / 2;
    if (radius * 2 > rect.h) radius = rect.h / 2;
    set_color(r, c);
    SDL_Rect middle = {rect.x + radius, rect.y, rect.w - 2 * radius, rect.h};
    SDL_RenderFillRect(r, &middle);
    middle.x = rect.x; middle.y = rect.y + radius; middle.w = rect.w; middle.h = rect.h - 2 * radius;
    SDL_RenderFillRect(r, &middle);
    for (y = 0; y < radius; ++y) {
        int dx = (int)sqrt((double)(radius * radius - (radius - y) * (radius - y)));
        SDL_RenderDrawLine(r, rect.x + radius - dx, rect.y + y,
                           rect.x + rect.w - radius + dx - 1, rect.y + y);
        SDL_RenderDrawLine(r, rect.x + radius - dx, rect.y + rect.h - y - 1,
                           rect.x + rect.w - radius + dx - 1, rect.y + rect.h - y - 1);
    }
}

static void stroke_round(SDL_Renderer *r, SDL_Rect rect, int radius, Color c) {
    int i;
    set_color(r, c);
    for (i = 0; i < 4; ++i) {
        SDL_Rect part = rect;
        if (i == 0) { part.y += radius; part.h -= 2 * radius; }
        if (i == 1) { part.x += radius; part.w -= 2 * radius; }
        if (i == 2) { part.x += radius; part.w -= 2 * radius; part.y = rect.y; part.h = 1; }
        if (i == 3) { part.x += radius; part.w -= 2 * radius; part.y = rect.y + rect.h - 1; part.h = 1; }
        SDL_RenderDrawRect(r, &part);
    }
}

static void draw_circle(SDL_Renderer *r, int cx, int cy, int radius, Color c, int filled) {
    int y;
    set_color(r, c);
    for (y = -radius; y <= radius; ++y) {
        int x = (int)sqrt((double)(radius * radius - y * y));
        if (filled) SDL_RenderDrawLine(r, cx - x, cy + y, cx + x, cy + y);
        else { SDL_RenderDrawPoint(r, cx - x, cy + y); SDL_RenderDrawPoint(r, cx + x, cy + y); }
    }
}

static void draw_text(ShellState *s, const char *value, int x, int y, Color color, TTF_Font *font) {
    SDL_Surface *surface;
    SDL_Texture *texture;
    SDL_Rect dst;
    if (value == NULL || font == NULL || value[0] == '\0') return;
    surface = TTF_RenderUTF8_Blended(font, value, (SDL_Color){color.r, color.g, color.b, color.a});
    if (surface == NULL) return;
    texture = SDL_CreateTextureFromSurface(s->renderer, surface);
    if (texture != NULL) {
        dst = (SDL_Rect){x, y, surface->w, surface->h};
        SDL_RenderCopy(s->renderer, texture, NULL, &dst);
        SDL_DestroyTexture(texture);
    }
    SDL_FreeSurface(surface);
}

static void draw_text_center(ShellState *s, const char *value, int cx, int y, Color color, TTF_Font *font) {
    int w = 0, h = 0;
    if (font != NULL) (void)TTF_SizeUTF8(font, value, &w, &h);
    (void)h;
    draw_text(s, value, cx - w / 2, y, color, font);
}

static int point_in(SDL_Rect r, int x, int y) { return x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h; }
static int clamp_int(int value, int low, int high) { return value < low ? low : (value > high ? high : value); }

static int open_font(const char *path, int size, TTF_Font **out) {
    *out = TTF_OpenFont(path, size);
    return *out != NULL;
}

static int load_fonts(ShellState *s) {
    const char *regular[] = {
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSans.ttf"
    };
    const char *bold[] = {
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation2/LiberationSans-Bold.ttf"
    };
    size_t i;
    for (i = 0; i < sizeof(regular) / sizeof(regular[0]); ++i) if (open_font(regular[i], 16, &s->font)) break;
    for (i = 0; i < sizeof(regular) / sizeof(regular[0]); ++i) if (open_font(regular[i], 13, &s->font_small)) break;
    for (i = 0; i < sizeof(bold) / sizeof(bold[0]); ++i) if (open_font(bold[i], 18, &s->font_bold)) break;
    return s->font != NULL && s->font_small != NULL && s->font_bold != NULL;
}

static const char *app_name(AppId app) { return app >= 0 && app < APP_COUNT ? APP_INFO[app].name : "Application"; }

static void terminal_add(ShellState *s, const char *text) {
    int i;
    if (s->terminal_line_count >= MAX_TERMINAL_LINES) {
        for (i = 1; i < MAX_TERMINAL_LINES; ++i)
            memcpy(s->terminal_lines[i - 1], s->terminal_lines[i], TERMINAL_LINE_LENGTH);
        s->terminal_line_count = MAX_TERMINAL_LINES - 1;
    }
    (void)snprintf(s->terminal_lines[s->terminal_line_count], TERMINAL_LINE_LENGTH, "%s", text);
    ++s->terminal_line_count;
}

static void execute_terminal(ShellState *s) {
    char output[TERMINAL_LINE_LENGTH];
    const char *cmd = s->terminal_input;
    struct tm now_tm;
    time_t now = time(NULL);
    if (cmd[0] == '\0') return;
    (void)snprintf(output, sizeof(output), "alphex@desktop:~$ %s", cmd);
    terminal_add(s, output);
    if (strcmp(cmd, "help") == 0) {
        terminal_add(s, "help  clear  ls  pwd  uname  whoami  date  free  version  neofetch");
        terminal_add(s, "This is the preview shell; external host commands are disabled.");
    } else if (strcmp(cmd, "clear") == 0) {
        s->terminal_line_count = 0;
    } else if (strcmp(cmd, "ls") == 0) {
        terminal_add(s, "Desktop  Documents  Downloads  Pictures  Music  Videos  System");
    } else if (strcmp(cmd, "pwd") == 0) {
        terminal_add(s, "/home/alphex");
    } else if (strcmp(cmd, "whoami") == 0) {
        terminal_add(s, "alphex");
    } else if (strcmp(cmd, "uname") == 0 || strcmp(cmd, "uname -a") == 0) {
        terminal_add(s, "Alphex Desktop 1.0 | CPU software renderer | preview runtime");
    } else if (strcmp(cmd, "date") == 0) {
        localtime_r(&now, &now_tm);
        (void)strftime(output, sizeof(output), "%a %d %b %Y %H:%M:%S", &now_tm);
        terminal_add(s, output);
    } else if (strcmp(cmd, "free") == 0 || strcmp(cmd, "free -h") == 0) {
        terminal_add(s, "RAM target: 128 MiB | This UI process is not the complete OS memory profile.");
    } else if (strcmp(cmd, "version") == 0) {
        terminal_add(s, ALPHEX_VERSION);
    } else if (strcmp(cmd, "neofetch") == 0) {
        terminal_add(s, "     /\\       ALPHEX DESKTOP OS");
        terminal_add(s, "    /  \\      Version " ALPHEX_VERSION);
        terminal_add(s, "   /____\\     SDL2 software renderer");
        terminal_add(s, "   CPU-first | 2D shell | no GPU required");
    } else {
        terminal_add(s, "Command not found. Type 'help' for supported preview commands.");
    }
    s->terminal_input[0] = '\0';
    s->terminal_input_length = 0;
}

static void open_app(ShellState *s, AppId app) {
    int i;
    AppWindow *w = NULL;
    if (app < 0 || app >= APP_COUNT) return;
    for (i = 0; i < MAX_WINDOWS; ++i) {
        if (s->windows[i].open && s->windows[i].app == app) {
            w = &s->windows[i]; w->minimized = 0;
            s->active_window = i; s->top_window = i;
            s->show_start = 0; s->show_quick = 0; s->show_notifications = 0;
            return;
        }
    }
    for (i = 0; i < MAX_WINDOWS; ++i) if (!s->windows[i].open) { w = &s->windows[i]; break; }
    if (w == NULL) {
        for (i = 0; i < MAX_WINDOWS; ++i) if (s->windows[i].minimized) { w = &s->windows[i]; break; }
    }
    if (w == NULL) return;
    memset(w, 0, sizeof(*w)); w->open = 1; w->app = app;
    w->rect.w = s->width < 940 ? s->width - 90 : 840;
    w->rect.h = s->height < 650 ? s->height - 125 : 560;
    if (w->rect.w < WINDOW_MIN_WIDTH) w->rect.w = WINDOW_MIN_WIDTH;
    if (w->rect.h < WINDOW_MIN_HEIGHT) w->rect.h = WINDOW_MIN_HEIGHT;
    w->rect.x = (s->width - w->rect.w) / 2 + (i % 4) * 14;
    w->rect.y = (s->height - TASKBAR_HEIGHT - w->rect.h) / 2 + (i % 4) * 10;
    w->rect.x = clamp_int(w->rect.x, 12, s->width - w->rect.w - 12);
    w->rect.y = clamp_int(w->rect.y, TOP_PANEL_HEIGHT + 8, s->height - TASKBAR_HEIGHT - 90);
    if (app == APP_TERMINAL && s->terminal_line_count == 0) {
        terminal_add(s, "Alphex preview shell [built-in commands only]");
        terminal_add(s, "Type 'help' to see available commands.");
    }
    s->active_window = i; s->top_window = i;
    s->show_start = 0; s->show_quick = 0; s->show_notifications = 0; s->input_focus = 0;
}

static void close_active(ShellState *s) {
    if (s->active_window >= 0 && s->active_window < MAX_WINDOWS) {
        memset(&s->windows[s->active_window], 0, sizeof(s->windows[s->active_window]));
        s->active_window = -1;
    }
    s->input_focus = 0;
}

static void move_window_to_front(ShellState *s, int index) {
    if (index < 0 || index >= MAX_WINDOWS || !s->windows[index].open) return;
    s->active_window = index; s->top_window = index;
}

static void draw_app_icon(ShellState *s, AppId app, int x, int y, int size, int selected) {
    SDL_Rect icon = {x, y, size, size};
    Color bg = APP_INFO[app].accent;
    char glyph[8];
    if (selected) fill_round(s->renderer, (SDL_Rect){x - 4, y - 4, size + 8, size + 8}, 12,
                             s->dark_theme ? (Color){48, 68, 99, 255} : (Color){226, 236, 249, 255});
    fill_round(s->renderer, icon, size / 4, bg);
    (void)snprintf(glyph, sizeof(glyph), "%s", APP_INFO[app].glyph);
    draw_text_center(s, glyph, x + size / 2, y + (size - 24) / 2, C_WHITE, s->font_bold);
}

static void draw_desktop_icon(ShellState *s, AppId app, int x, int y, int index) {
    draw_app_icon(s, app, x + 10, y, 42, 0);
    draw_text_center(s, app_name(app), x + 31, y + 47, C_WHITE, s->font_small);
    (void)index;
}

static void draw_wallpaper(ShellState *s) {
    int y, x;
    const int cx = s->width / 2;
    const int cy = (s->height - TASKBAR_HEIGHT) / 2 - 8;
    Color a = s->wallpaper == 1 ? (Color){12, 48, 83, 255} :
              s->wallpaper == 2 ? (Color){35, 51, 76, 255} : (Color){0, 94, 139, 255};
    Color b = s->wallpaper == 1 ? (Color){18, 103, 145, 255} :
              s->wallpaper == 2 ? (Color){77, 90, 116, 255} : (Color){12, 153, 184, 255};

    /* Alpine's classic Xfce desktop is known for its clear blue wallpaper.
       Alphex uses an original teal-blue gradient and its own mountain mark. */
    for (y = 0; y < s->height; ++y) {
        float t = (float)y / (float)(s->height > 1 ? s->height - 1 : 1);
        Color c = {
            (Uint8)(a.r + (b.r - a.r) * t),
            (Uint8)(a.g + (b.g - a.g) * t),
            (Uint8)(a.b + (b.b - a.b) * t), 255
        };
        line(s->renderer, 0, y, s->width, y, c);
    }

    /* Quiet background rings, intentionally lower contrast than the desktop icons. */
    for (x = 0; x < 5; ++x) {
        int radius = 130 + x * 42;
        draw_circle(s->renderer, cx, cy - 6, radius,
                    (Color){188, 229, 244, (Uint8)(34 - x * 5)}, 0);
    }

    /* Original Alphex mountain/hexagon symbol; no Alpine mouse or wordmark assets. */
    {
        const int hx[6] = {cx, cx + 82, cx + 82, cx, cx - 82, cx - 82};
        const int hy[6] = {cy - 96, cy - 48, cy + 48, cy + 96, cy + 48, cy - 48};
        int i;
        for (i = 0; i < 6; ++i) {
            int j = (i + 1) % 6;
            line(s->renderer, hx[i], hy[i], hx[j], hy[j], (Color){232, 248, 255, 225});
        }
        line(s->renderer, cx - 48, cy + 35, cx - 2, cy - 38, (Color){255, 255, 255, 245});
        line(s->renderer, cx - 2, cy - 38, cx + 28, cy + 8, (Color){255, 255, 255, 245});
        line(s->renderer, cx + 28, cy + 8, cx + 53, cy - 24, (Color){255, 255, 255, 245});
        line(s->renderer, cx + 53, cy - 24, cx + 72, cy + 35, (Color){255, 255, 255, 245});
        line(s->renderer, cx - 48, cy + 35, cx + 72, cy + 35, (Color){255, 255, 255, 245});
    }
    draw_text_center(s, "ALPHEX", cx, cy + 112, C_WHITE, s->font_bold);
    draw_text_center(s, "UNIVERSAL DESKTOP", cx, cy + 140,
                     (Color){218, 240, 249, 235}, s->font_small);
    draw_text_center(s, "Workspace 1", cx, s->height - TASKBAR_HEIGHT - 34,
                     (Color){220, 239, 248, 190}, s->font_small);
}
static int is_app_visible(ShellState *s, AppId app) {
    int i;
    for (i = 0; i < MAX_WINDOWS; ++i)
        if (s->windows[i].open && !s->windows[i].minimized && s->windows[i].app == app) return 1;
    return 0;
}

static void draw_taskbar(ShellState *s) {
    int i;
    const AppId pinned[] = {
        APP_FILES, APP_TERMINAL, APP_BROWSER, APP_SETTINGS,
        APP_EDITOR, APP_MONITOR, APP_COMODEL, APP_STORE
    };
    const int dock_w = 440;
    const int dock_h = 52;
    const int dock_x = (s->width - dock_w) / 2;
    const int dock_y = s->height - TASKBAR_HEIGHT + 6;
    char clock_text[64], date_text[64];
    time_t now = time(NULL);
    struct tm local;
    SDL_Rect top = {0, 0, s->width, TOP_PANEL_HEIGHT};
    SDL_Rect dock = {dock_x, dock_y, dock_w, dock_h};

    /* Traditional thin top panel: Applications / Places / System / status clock. */
    fill_rect(s->renderer, top, (Color){238, 242, 247, 248});
    line(s->renderer, 0, TOP_PANEL_HEIGHT - 1, s->width, TOP_PANEL_HEIGHT - 1,
         (Color){190, 201, 214, 255});

    fill_round(s->renderer, (SDL_Rect){8, 4, 122, 26}, 5,
               s->show_start ? (Color){206, 224, 242, 255} : (Color){231, 236, 243, 255});
    fill_round(s->renderer, (SDL_Rect){13, 8, 18, 18}, 4, (Color){25, 112, 166, 255});
    draw_text_center(s, "A", 22, 8, C_WHITE, s->font_small);
    draw_text(s, "Applications", 38, 9, (Color){38, 51, 67, 255}, s->font_small);

    fill_round(s->renderer, (SDL_Rect){136, 4, 62, 26}, 5,
               (Color){231, 236, 243, 255});
    draw_text(s, "Places", 148, 9, (Color){45, 57, 72, 255}, s->font_small);
    fill_round(s->renderer, (SDL_Rect){204, 4, 68, 26}, 5,
               (Color){231, 236, 243, 255});
    draw_text(s, "System", 216, 9, (Color){45, 57, 72, 255}, s->font_small);
    draw_text(s, "Alphex Desktop", 292, 9, (Color){105, 119, 137, 255}, s->font_small);

    /* Status area at the right side of the top panel. */
    draw_text(s, s->wifi_enabled ? "●" : "○", s->width - 218, 9,
              s->wifi_enabled ? (Color){39, 143, 105, 255} : (Color){113, 126, 143, 255},
              s->font_small);
    draw_text(s, "◖", s->width - 190, 8, (Color){81, 98, 117, 255}, s->font_small);
    draw_text(s, "▰", s->width - 164, 8, (Color){81, 98, 117, 255}, s->font_small);
    line(s->renderer, s->width - 142, 7, s->width - 142, 27, (Color){197, 207, 218, 255});
    localtime_r(&now, &local);
    (void)strftime(clock_text, sizeof(clock_text), "%H:%M", &local);
    (void)strftime(date_text, sizeof(date_text), "%a %d %b", &local);
    draw_text(s, clock_text, s->width - 128, 5, (Color){42, 55, 71, 255}, s->font_small);
    draw_text(s, date_text, s->width - 128, 19, (Color){101, 115, 133, 255}, s->font_small);

    /* Centered launcher dock, with small running indicators like a lightweight desktop. */
    fill_round(s->renderer, dock, 9, (Color){18, 45, 66, 228});
    stroke_round(s->renderer, dock, 9, (Color){188, 219, 233, 200});
    for (i = 0; i < 8; ++i) {
        int x = dock_x + 10 + i * 52;
        int selected = s->active_window >= 0 &&
                       s->windows[s->active_window].app == pinned[i] &&
                       !s->windows[s->active_window].minimized;
        draw_app_icon(s, pinned[i], x, dock_y + 7, 34, selected);
        if (is_app_visible(s, pinned[i])) {
            fill_round(s->renderer, (SDL_Rect){x + 13, dock_y + 44, 8, 3}, 1,
                       (Color){135, 222, 250, 255});
        }
    }
}
static void draw_start_menu(ShellState *s) {
    SDL_Rect panel = {12, TOP_PANEL_HEIGHT + 8, 560, 492};
    int i, x, y;
    if (panel.y + panel.h > s->height - TASKBAR_HEIGHT - 8)
        panel.h = s->height - TASKBAR_HEIGHT - panel.y - 8;
    fill_round(s->renderer, panel, 9, (Color){245, 248, 251, 250});
    stroke_round(s->renderer, panel, 9, (Color){173, 188, 205, 255});
    fill_rect(s->renderer, (SDL_Rect){panel.x + 1, panel.y + 1, panel.w - 2, 42},
              (Color){231, 237, 244, 255});
    draw_text(s, "Applications", panel.x + 18, panel.y + 13,
              (Color){38, 55, 74, 255}, s->font_bold);
    draw_text(s, "Alphex Desktop", panel.x + panel.w - 132, panel.y + 15,
              (Color){103, 118, 138, 255}, s->font_small);
    draw_text(s, "Find an application", panel.x + 20, panel.y + 56,
              (Color){83, 100, 120, 255}, s->font_small);
    fill_round(s->renderer, (SDL_Rect){panel.x + 18, panel.y + 78, panel.w - 36, 38}, 5,
               (Color){255, 255, 255, 255});
    stroke_round(s->renderer, (SDL_Rect){panel.x + 18, panel.y + 78, panel.w - 36, 38}, 5,
                 (Color){190, 202, 216, 255});
    draw_text(s, "⌕", panel.x + 30, panel.y + 83, (Color){105, 120, 139, 255}, s->font_bold);
    draw_text(s, s->search[0] ? s->search : "Type to search applications...",
              panel.x + 58, panel.y + 90,
              s->search[0] ? (Color){37, 53, 72, 255} : (Color){125, 139, 156, 255},
              s->font_small);
    draw_text(s, "FREQUENTLY USED", panel.x + 20, panel.y + 132,
              (Color){98, 113, 132, 255}, s->font_bold);
    draw_text(s, "All applications  →", panel.x + panel.w - 144, panel.y + 132,
              (Color){72, 104, 137, 255}, s->font_small);
    for (i = 0; i < 8; ++i) {
        AppId app = (AppId[]){APP_FILES, APP_TERMINAL, APP_BROWSER, APP_SETTINGS,
                              APP_EDITOR, APP_MONITOR, APP_CALCULATOR, APP_STORE}[i];
        x = panel.x + 22 + (i % 4) * 130;
        y = panel.y + 158 + (i / 4) * 92;
        fill_round(s->renderer, (SDL_Rect){x, y, 116, 76}, 5, (Color){236, 241, 247, 255});
        draw_app_icon(s, app, x + 39, y + 8, 34, 0);
        draw_text_center(s, app_name(app), x + 58, y + 48,
                         (Color){40, 55, 73, 255}, s->font_small);
    }
    line(s->renderer, panel.x + 18, panel.y + 354,
         panel.x + panel.w - 18, panel.y + 354, (Color){203, 213, 224, 255});
    draw_text(s, "RECENT", panel.x + 20, panel.y + 370,
              (Color){98, 113, 132, 255}, s->font_bold);
    draw_text(s, "Alphex Desktop getting started", panel.x + 20, panel.y + 397,
              (Color){44, 60, 78, 255}, s->font_small);
    draw_text(s, "System profile and desktop basics", panel.x + 20, panel.y + 419,
              (Color){111, 126, 145, 255}, s->font_small);
    draw_text(s, "Alphex · Local preview", panel.x + 20, panel.y + 464,
              (Color){111, 126, 145, 255}, s->font_small);
    draw_text(s, "Power", panel.x + panel.w - 62, panel.y + 464,
              (Color){57, 73, 92, 255}, s->font_small);
}
static void draw_quick_panel(ShellState *s) {
    SDL_Rect panel = {s->width - 326, TOP_PANEL_HEIGHT + 8, 304, 334};
    if (panel.y < 8) panel.y = 8;
    fill_round(s->renderer, panel, 20, theme_panel(s)); stroke_round(s->renderer, panel, 20, theme_line(s));
    draw_text(s, "Quick settings", panel.x + 22, panel.y + 20, theme_text(s), s->font_bold);
    fill_round(s->renderer, (SDL_Rect){panel.x + 20, panel.y + 62, 124, 64}, 13,
               s->wifi_enabled ? (Color){37, 102, 190, 255} : theme_card(s));
    draw_text(s, "◉  Wi-Fi", panel.x + 34, panel.y + 73, s->wifi_enabled ? C_WHITE : theme_text(s), s->font_bold);
    draw_text(s, s->wifi_enabled ? "Connected" : "Off", panel.x + 34, panel.y + 99,
              s->wifi_enabled ? (Color){223, 237, 255, 255} : theme_muted(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){panel.x + 158, panel.y + 62, 124, 64}, 13,
               s->bluetooth_enabled ? (Color){37, 102, 190, 255} : theme_card(s));
    draw_text(s, "ᛒ  Bluetooth", panel.x + 170, panel.y + 73,
              s->bluetooth_enabled ? C_WHITE : theme_text(s), s->font_small);
    draw_text(s, s->bluetooth_enabled ? "On" : "Off", panel.x + 170, panel.y + 99,
              s->bluetooth_enabled ? (Color){223, 237, 255, 255} : theme_muted(s), s->font_small);
    draw_text(s, "Brightness", panel.x + 22, panel.y + 148, theme_text(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){panel.x + 22, panel.y + 174, 260, 7}, 4, theme_line(s));
    fill_round(s->renderer, (SDL_Rect){panel.x + 22, panel.y + 174, 260 * s->brightness / 100, 7}, 4, (Color){65, 151, 241, 255});
    draw_text(s, "Volume", panel.x + 22, panel.y + 202, theme_text(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){panel.x + 22, panel.y + 228, 260, 7}, 4, theme_line(s));
    fill_round(s->renderer, (SDL_Rect){panel.x + 22, panel.y + 228, 260 * s->volume / 100, 7}, 4, (Color){65, 151, 241, 255});
    line(s->renderer, panel.x + 20, panel.y + 258, panel.x + panel.w - 20, panel.y + 258, theme_line(s));
    draw_text(s, "Night light", panel.x + 22, panel.y + 274, theme_text(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){panel.x + 244, panel.y + 270, 38, 21}, 11,
               s->night_light ? (Color){43, 130, 221, 255} : theme_line(s));
    draw_circle(s->renderer, s->night_light ? panel.x + 270 : panel.x + 255, panel.y + 280, 7, C_WHITE, 1);
    draw_text(s, "Preview controls only", panel.x + 22, panel.y + 309, theme_muted(s), s->font_small);
}

static void draw_notifications(ShellState *s) {
    SDL_Rect p = {s->width - 360, TOP_PANEL_HEIGHT + 8, 338, 220};
    fill_round(s->renderer, p, 20, theme_panel(s)); stroke_round(s->renderer, p, 20, theme_line(s));
    draw_text(s, "Notifications", p.x + 22, p.y + 20, theme_text(s), s->font_bold);
    fill_round(s->renderer, (SDL_Rect){p.x + 18, p.y + 62, p.w - 36, 67}, 12, theme_card(s));
    draw_text(s, "Welcome to Alphex Desktop", p.x + 34, p.y + 73, theme_text(s), s->font_small);
    draw_text(s, "Your visual shell is running in preview mode.", p.x + 34, p.y + 96, theme_muted(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){p.x + 18, p.y + 140, p.w - 36, 60}, 12, theme_card(s));
    draw_text(s, "System status", p.x + 34, p.y + 151, theme_text(s), s->font_small);
    draw_text(s, "CPU software renderer · no GPU required", p.x + 34, p.y + 174, theme_muted(s), s->font_small);
}

static void draw_card(ShellState *s, SDL_Rect r, const char *title, const char *subtitle) {
    fill_round(s->renderer, r, 13, theme_card(s));
    draw_text(s, title, r.x + 14, r.y + 12, theme_text(s), s->font_bold);
    if (subtitle != NULL) draw_text(s, subtitle, r.x + 14, r.y + 39, theme_muted(s), s->font_small);
}

static void draw_files_content(ShellState *s, SDL_Rect c) {
    const char *folders[] = {"Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "System", "Recycle Bin"};
    int i, col, row;
    draw_text(s, "Home  /  Browse", c.x + 24, c.y + 18, theme_muted(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){c.x + 22, c.y + 48, c.w - 44, 34}, 9, theme_card(s));
    draw_text(s, s->file_path[0] ? s->file_path : "Home", c.x + 38, c.y + 57, theme_text(s), s->font_small);
    for (i = 0; i < 8; ++i) {
        col = i % 4; row = i / 4;
        SDL_Rect r = {c.x + 22 + col * ((c.w - 60) / 4), c.y + 100 + row * 88,
                      (c.w - 76) / 4, 72};
        fill_round(s->renderer, r, 11, theme_card(s));
        fill_round(s->renderer, (SDL_Rect){r.x + 12, r.y + 17, 30, 25}, 6, (Color){72, 146, 222, 255});
        draw_text(s, folders[i], r.x + 51, r.y + 21, theme_text(s), s->font_small);
        draw_text(s, i == 6 ? "System preview" : "Folder", r.x + 51, r.y + 43, theme_muted(s), s->font_small);
    }
    draw_text(s, "This is a lightweight demo file view. Native disk mounting is not connected yet.",
              c.x + 24, c.y + c.h - 36, theme_muted(s), s->font_small);
}

static void draw_terminal_content(ShellState *s, SDL_Rect c) {
    int i, y = c.y + 18;
    Color green = {130, 222, 170, 255};
    fill_round(s->renderer, (SDL_Rect){c.x + 18, c.y + 14, c.w - 36, c.h - 28}, 12, (Color){10, 16, 27, 255});
    for (i = 0; i < s->terminal_line_count; ++i) {
        draw_text(s, s->terminal_lines[i], c.x + 34, y, i == 0 ? (Color){118, 185, 255, 255} : green, s->font_small);
        y += 23;
    }
    if (y > c.y + c.h - 52) y = c.y + c.h - 52;
    draw_text(s, "alphex@desktop:~$", c.x + 34, c.y + c.h - 48, green, s->font_small);
    draw_text(s, s->terminal_input, c.x + 170, c.y + c.h - 48, C_WHITE, s->font_small);
    if ((SDL_GetTicks() / 500U) % 2U == 0U) {
        int text_w = 0, text_h = 0;
        (void)TTF_SizeUTF8(s->font_small, s->terminal_input, &text_w, &text_h); (void)text_h;
        fill_rect(s->renderer, (SDL_Rect){c.x + 172 + text_w, c.y + c.h - 45, 7, 14}, green);
    }
}

static void draw_settings_content(ShellState *s, SDL_Rect c) {
    const char *labels[] = {"Appearance", "Display", "Personalization", "Accessibility", "Sound", "About"};
    const char *desc[] = {"Theme and desktop style", "Resolution and layout", "Wallpaper and colors",
                          "Readable interface options", "Volume preview", "Version and system details"};
    int i;
    for (i = 0; i < 6; ++i) {
        SDL_Rect r = {c.x + 22, c.y + 16 + i * 63, 225, 52};
        fill_round(s->renderer, r, 10, theme_card(s));
        draw_text(s, labels[i], r.x + 13, r.y + 7, theme_text(s), s->font_small);
        draw_text(s, desc[i], r.x + 13, r.y + 29, theme_muted(s), s->font_small);
    }
    SDL_Rect right = {c.x + 270, c.y + 16, c.w - 292, c.h - 32};
    draw_card(s, right, "Desktop appearance", "Changes apply to this preview session.");
    fill_round(s->renderer, (SDL_Rect){right.x + 16, right.y + 73, 126, 48}, 10,
               s->dark_theme ? (Color){34, 49, 72, 255} : (Color){233, 240, 249, 255});
    draw_text(s, s->dark_theme ? "●  Dark mode" : "○  Light mode", right.x + 28, right.y + 88, theme_text(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){right.x + 154, right.y + 73, 126, 48}, 10,
               s->dark_theme ? (Color){34, 49, 72, 255} : (Color){233, 240, 249, 255});
    draw_text(s, "Wallpaper  →", right.x + 166, right.y + 88, theme_text(s), s->font_small);
    draw_text(s, "Preview profile", right.x + 16, right.y + 147, theme_text(s), s->font_bold);
    draw_text(s, "Renderer: SDL2 software / CPU", right.x + 16, right.y + 177, theme_muted(s), s->font_small);
    draw_text(s, "GPU required: No", right.x + 16, right.y + 202, theme_muted(s), s->font_small);
    draw_text(s, "AARI / device services: not connected", right.x + 16, right.y + 227, theme_muted(s), s->font_small);
}

static void draw_monitor_content(ShellState *s, SDL_Rect c) {
    long pages = 0;
    long page_size = sysconf(_SC_PAGESIZE);
    FILE *f = fopen("/proc/self/statm", "r");
    char label[80];
    if (f != NULL) { if (fscanf(f, "%ld", &pages) != 1) pages = 0; fclose(f); }
    draw_card(s, (SDL_Rect){c.x + 22, c.y + 20, (c.w - 66) / 3, 104}, "Renderer", "CPU / SDL software");
    draw_card(s, (SDL_Rect){c.x + 44 + (c.w - 66) / 3, c.y + 20, (c.w - 66) / 3, 104}, "Frame rate", "Measured preview FPS");
    draw_card(s, (SDL_Rect){c.x + 66 + 2 * (c.w - 66) / 3, c.y + 20, (c.w - 66) / 3, 104}, "GPU", "Not required");
    (void)snprintf(label, sizeof(label), "%d FPS", s->fps);
    draw_text(s, label, c.x + 42 + (c.w - 66) / 3, c.y + 66, (Color){78, 168, 247, 255}, s->font_bold);
    draw_text(s, "Performance", c.x + 26, c.y + 152, theme_text(s), s->font_bold);
    fill_round(s->renderer, (SDL_Rect){c.x + 26, c.y + 185, c.w - 52, 12}, 6, theme_line(s));
    fill_round(s->renderer, (SDL_Rect){c.x + 26, c.y + 185, (c.w - 52) * clamp_int(s->fps, 0, 160) / 160, 12}, 6,
               (Color){57, 153, 238, 255});
    draw_text(s, label, c.x + 26, c.y + 212, theme_muted(s), s->font_small);
    draw_text(s, "Memory", c.x + 26, c.y + 256, theme_text(s), s->font_bold);
    draw_text(s, page_size > 0 ? "Process footprint is shown as a live OS metric." : "Process memory metric unavailable.",
              c.x + 26, c.y + 285, theme_muted(s), s->font_small);
    draw_text(s, "128 MiB is the system target, not a verified whole-OS result.", c.x + 26, c.y + 315, theme_muted(s), s->font_small);
    (void)snprintf(label, sizeof(label), "RSS pages: %ld", pages);
    draw_text(s, label, c.x + 26, c.y + 340, theme_muted(s), s->font_small);
}

static void draw_editor_content(ShellState *s, SDL_Rect c) {
    fill_round(s->renderer, (SDL_Rect){c.x + 18, c.y + 16, c.w - 36, c.h - 64}, 10, theme_card(s));
    draw_text(s, s->editor_text[0] ? s->editor_text : "Start writing here...", c.x + 34, c.y + 30,
              s->editor_text[0] ? theme_text(s) : theme_muted(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){c.x + c.w - 146, c.y + c.h - 40, 112, 28}, 8, (Color){37, 108, 204, 255});
    draw_text_center(s, "Save note", c.x + c.w - 90, c.y + c.h - 35, C_WHITE, s->font_small);
    draw_text(s, "Text is stored in the preview container as alphex-note.txt.", c.x + 22, c.y + c.h - 36,
              theme_muted(s), s->font_small);
}

static void draw_calculator_content(ShellState *s, SDL_Rect c) {
    int row, col;
    const char *keys[] = {"7", "8", "9", "÷", "4", "5", "6", "×", "1", "2", "3", "−", "C", "0", ".", "+"};
    fill_round(s->renderer, (SDL_Rect){c.x + 24, c.y + 22, c.w - 48, 64}, 12, theme_card(s));
    draw_text(s, s->calculator[0] ? s->calculator : "0", c.x + 42, c.y + 42, theme_text(s), s->font_bold);
    for (row = 0; row < 4; ++row) for (col = 0; col < 4; ++col) {
        int index = row * 4 + col;
        SDL_Rect r = {c.x + 24 + col * ((c.w - 64) / 4), c.y + 106 + row * 56,
                      (c.w - 76) / 4, 44};
        fill_round(s->renderer, r, 9, col == 3 ? (Color){44, 112, 197, 255} : theme_card(s));
        draw_text_center(s, keys[index], r.x + r.w / 2, r.y + 12, col == 3 ? C_WHITE : theme_text(s), s->font_bold);
    }
    draw_text(s, "Enter calculates  ·  Backspace deletes  ·  C clears", c.x + 24, c.y + c.h - 28,
              theme_muted(s), s->font_small);
}

static void draw_calendar_content(ShellState *s, SDL_Rect c) {
    time_t now = time(NULL); struct tm t; char date[128], timebuf[64];
    localtime_r(&now, &t);
    (void)strftime(date, sizeof(date), "%A, %d %B %Y", &t);
    (void)strftime(timebuf, sizeof(timebuf), "%H:%M:%S", &t);
    draw_text(s, date, c.x + 28, c.y + 26, theme_muted(s), s->font_small);
    draw_text(s, timebuf, c.x + 28, c.y + 60, theme_text(s), s->font_bold);
    draw_card(s, (SDL_Rect){c.x + 28, c.y + 112, c.w - 56, 118}, "Today", "No events are scheduled in this local preview.");
    draw_text(s, "Calendar sync and account integration are not connected.", c.x + 28, c.y + 260, theme_muted(s), s->font_small);
}

static void draw_browser_content(ShellState *s, SDL_Rect c) {
    fill_round(s->renderer, (SDL_Rect){c.x + 20, c.y + 18, c.w - 40, 38}, 10, theme_card(s));
    draw_text(s, s->browser_url[0] ? s->browser_url : "Search or enter a web address", c.x + 36, c.y + 29,
              s->browser_url[0] ? theme_text(s) : theme_muted(s), s->font_small);
    draw_text_center(s, "A", c.x + c.w / 2, c.y + 104, (Color){71, 158, 241, 255}, s->font_bold);
    draw_text_center(s, "Alphex Web", c.x + c.w / 2, c.y + 144, theme_text(s), s->font_bold);
    draw_text_center(s, "A lightweight browser entry point", c.x + c.w / 2, c.y + 176, theme_muted(s), s->font_small);
    draw_card(s, (SDL_Rect){c.x + 36, c.y + 224, (c.w - 88) / 2, 72}, "OpenAI", "https://openai.com");
    draw_card(s, (SDL_Rect){c.x + 52 + (c.w - 88) / 2, c.y + 224, (c.w - 88) / 2, 72}, "NepsenX", "https://nepsenx.pages.dev");
    draw_text_center(s, "Web engine is not bundled in this foundation preview.", c.x + c.w / 2, c.y + c.h - 42, theme_muted(s), s->font_small);
}

static void draw_store_content(ShellState *s, SDL_Rect c) {
    int i;
    draw_text(s, "Built-in applications", c.x + 22, c.y + 14, theme_text(s), s->font_bold);
    for (i = 0; i < APP_COUNT; ++i) {
        int col = i % 3, row = i / 3;
        SDL_Rect r = {c.x + 20 + col * ((c.w - 58) / 3), c.y + 48 + row * 76,
                      (c.w - 78) / 3, 64};
        fill_round(s->renderer, r, 10, theme_card(s));
        draw_app_icon(s, (AppId)i, r.x + 9, r.y + 12, 36, 0);
        draw_text(s, app_name((AppId)i), r.x + 54, r.y + 12, theme_text(s), s->font_small);
        draw_text(s, s->installed[i] ? "Included" : "Not installed", r.x + 54, r.y + 36, theme_muted(s), s->font_small);
    }
    draw_text(s, "App Center is a built-in catalogue; package downloads are not connected yet.",
              c.x + 22, c.y + c.h - 26, theme_muted(s), s->font_small);
}

static void draw_comodel_content(ShellState *s, SDL_Rect c, float elapsed) {
    int i;
    AlphexPoint3 points[192]; AlphexPoint2 p;
    AlphexCamera camera = {245.0f, 0.5f, 8.0f};
    size_t count = alphex_scene_update(points, 192U, elapsed);
    SDL_Rect view = {c.x + 20, c.y + 18, c.w - 40, c.h - 62};
    fill_round(s->renderer, view, 14, (Color){8, 15, 29, 255});
    for (i = 0; i < (int)count; ++i) {
        if (alphex_project_point(&points[i], &camera, view.w, view.h, &p)) {
            set_color(s->renderer, (Color){p.red, p.green, p.blue, 255});
            SDL_RenderDrawPoint(s->renderer, view.x + p.x, view.y + p.y);
        }
    }
    draw_text(s, "Co-Model scene preview · CPU projected points · 2D output", c.x + 22, c.y + c.h - 31, theme_muted(s), s->font_small);
}

static void draw_help_content(ShellState *s, SDL_Rect c) {
    const char *lines[] = {
        "DESKTOP BASICS",
        "• Start button or Ctrl + Space: open the app menu",
        "• Double-click a desktop icon: launch that app",
        "• Drag a window by its title bar; use its controls to minimize or maximize",
        "• Alt + F4: close the active app window",
        "• Search from Start to find built-in apps",
        "BUILT-IN APPS",
        "Files · Browser entry · Terminal · Settings · System Monitor · Text Editor",
        "Calculator · Calendar · App Center · Co-Model · Help · About · Network · Trash",
        "PREVIEW LIMITS",
        "This is a desktop-shell prototype running as a user-space SDL application.",
        "Hardware drivers, real networking controls, web engine, package manager and native OS boot are not implemented."
    };
    int i;
    for (i = 0; i < 12; ++i)
        draw_text(s, lines[i], c.x + 26, c.y + 22 + i * 31,
                  (i == 0 || i == 6 || i == 9) ? theme_text(s) : theme_muted(s),
                  (i == 0 || i == 6 || i == 9) ? s->font_bold : s->font_small);
}

static void draw_about_content(ShellState *s, SDL_Rect c) {
    fill_round(s->renderer, (SDL_Rect){c.x + 28, c.y + 28, 72, 72}, 20, (Color){37, 108, 204, 255});
    draw_text_center(s, "A", c.x + 64, c.y + 47, C_WHITE, s->font_bold);
    draw_text(s, "Alphex Desktop OS", c.x + 122, c.y + 30, theme_text(s), s->font_bold);
    draw_text(s, "1.0 Foundation · Desktop shell prototype", c.x + 122, c.y + 61, theme_muted(s), s->font_small);
    draw_text(s, "One core, two editions. Desktop is visual; Server is headless.", c.x + 28, c.y + 136, theme_text(s), s->font_small);
    draw_text(s, "Rendering: SDL2 software renderer (CPU)", c.x + 28, c.y + 178, theme_muted(s), s->font_small);
    draw_text(s, "GPU required: No", c.x + 28, c.y + 207, theme_muted(s), s->font_small);
    draw_text(s, "Native kernel boot: Not yet implemented", c.x + 28, c.y + 236, theme_muted(s), s->font_small);
    draw_text(s, "128 MiB RAM / 200 MiB storage are system targets, not verified full-OS measurements.",
              c.x + 28, c.y + 276, theme_muted(s), s->font_small);
}

static void draw_trash_content(ShellState *s, SDL_Rect c) {
    draw_text_center(s, "Recycle Bin is empty", c.x + c.w / 2, c.y + 100, theme_text(s), s->font_bold);
    draw_text_center(s, "Items moved here will appear in this preview.", c.x + c.w / 2, c.y + 138, theme_muted(s), s->font_small);
}

static void draw_network_content(ShellState *s, SDL_Rect c) {
    draw_card(s, (SDL_Rect){c.x + 24, c.y + 24, c.w - 48, 92}, "Network interface", "No host network adapter is managed by this preview.");
    draw_card(s, (SDL_Rect){c.x + 24, c.y + 132, (c.w - 62) / 2, 92}, "Wi-Fi preview", s->wifi_enabled ? "UI state: enabled" : "UI state: disabled");
    draw_card(s, (SDL_Rect){c.x + 38 + (c.w - 62) / 2, c.y + 132, (c.w - 62) / 2, 92}, "Bluetooth preview", s->bluetooth_enabled ? "UI state: enabled" : "UI state: disabled");
    draw_text(s, "These switches are visual preferences only; no device driver or radio is controlled.",
              c.x + 24, c.y + 260, theme_muted(s), s->font_small);
}

static void draw_app_window(ShellState *s, int index, float elapsed) {
    AppWindow *w = &s->windows[index];
    SDL_Rect r = w->rect;
    SDL_Rect content = {r.x + 1, r.y + 48, r.w - 2, r.h - 49};
    int active = index == s->active_window;
    Color frame = theme_panel(s);
    Color title = s->dark_theme ? (Color){27, 39, 58, 255} : (Color){230, 236, 243, 255};
    fill_round(s->renderer, (SDL_Rect){r.x + 3, r.y + 5, r.w, r.h}, 8, (Color){0, 0, 0, 48});
    fill_round(s->renderer, r, 8, frame);
    stroke_round(s->renderer, r, 8, active ? (Color){76, 139, 190, 255} : theme_line(s));
    fill_round(s->renderer, (SDL_Rect){r.x + 1, r.y + 1, r.w - 2, 48}, 7, title);
    fill_rect(s->renderer, (SDL_Rect){r.x + 1, r.y + 35, r.w - 2, 14}, title);
    draw_app_icon(s, w->app, r.x + 15, r.y + 10, 27, 0);
    draw_text(s, app_name(w->app), r.x + 54, r.y + 15, theme_text(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){r.x + r.w - 116, r.y + 10, 28, 27}, 7, theme_card(s));
    draw_text_center(s, "−", r.x + r.w - 102, r.y + 12, theme_text(s), s->font_bold);
    fill_round(s->renderer, (SDL_Rect){r.x + r.w - 80, r.y + 10, 28, 27}, 7, theme_card(s));
    draw_text_center(s, w->maximized ? "▢" : "□", r.x + r.w - 66, r.y + 15, theme_text(s), s->font_small);
    fill_round(s->renderer, (SDL_Rect){r.x + r.w - 44, r.y + 10, 28, 27}, 7, (Color){191, 65, 76, 255});
    draw_text_center(s, "×", r.x + r.w - 30, r.y + 12, C_WHITE, s->font_bold);
    fill_rect(s->renderer, content, theme_panel(s));
    switch (w->app) {
        case APP_FILES: draw_files_content(s, content); break;
        case APP_BROWSER: draw_browser_content(s, content); break;
        case APP_TERMINAL: draw_terminal_content(s, content); break;
        case APP_SETTINGS: draw_settings_content(s, content); break;
        case APP_MONITOR: draw_monitor_content(s, content); break;
        case APP_EDITOR: draw_editor_content(s, content); break;
        case APP_CALCULATOR: draw_calculator_content(s, content); break;
        case APP_CALENDAR: draw_calendar_content(s, content); break;
        case APP_STORE: draw_store_content(s, content); break;
        case APP_COMODEL: draw_comodel_content(s, content, elapsed); break;
        case APP_HELP: draw_help_content(s, content); break;
        case APP_ABOUT: draw_about_content(s, content); break;
        case APP_TRASH: draw_trash_content(s, content); break;
        case APP_NETWORK: draw_network_content(s, content); break;
        default: break;
    }
    if (w->rect.w > 260 && w->rect.h > 190)
        line(s->renderer, r.x + r.w - 18, r.y + r.h - 12, r.x + r.w - 8, r.y + r.h - 2, theme_muted(s));
}

static void draw_desktop(ShellState *s, float elapsed) {
    int i;
    draw_wallpaper(s);
    draw_desktop_icon(s, APP_FILES, 22, 62, 0);
    draw_desktop_icon(s, APP_BROWSER, 22, 146, 1);
    draw_desktop_icon(s, APP_TERMINAL, 22, 230, 2);
    draw_desktop_icon(s, APP_COMODEL, 22, 314, 3);
    draw_desktop_icon(s, APP_TRASH, 22, 398, 4);
    for (i = 0; i < MAX_WINDOWS; ++i)
        if (s->windows[i].open && !s->windows[i].minimized && i != s->active_window)
            draw_app_window(s, i, elapsed);
    if (s->active_window >= 0 && s->active_window < MAX_WINDOWS &&
        s->windows[s->active_window].open && !s->windows[s->active_window].minimized)
        draw_app_window(s, s->active_window, elapsed);
    draw_taskbar(s);
    if (s->show_start) draw_start_menu(s);
    if (s->show_quick) draw_quick_panel(s);
    if (s->show_notifications) draw_notifications(s);
    if (s->show_power) {
        SDL_Rect p = {s->width - 258, s->height - TASKBAR_HEIGHT - 166, 236, 148};
        fill_round(s->renderer, p, 9, (Color){245, 248, 251, 250});
        stroke_round(s->renderer, p, 9, (Color){173, 188, 205, 255});
        draw_text(s, "Preview session", p.x + 18, p.y + 18,
                  (Color){38, 55, 74, 255}, s->font_bold);
        draw_text(s, "Exit desktop preview", p.x + 18, p.y + 56,
                  (Color){103, 118, 138, 255}, s->font_small);
        draw_text(s, "Close this window to exit", p.x + 18, p.y + 83,
                  (Color){103, 118, 138, 255}, s->font_small);
        fill_round(s->renderer, (SDL_Rect){p.x + 18, p.y + 108, p.w - 36, 26}, 4,
                   (Color){180, 61, 74, 255});
        draw_text_center(s, "Exit preview", p.x + p.w / 2, p.y + 112,
                         C_WHITE, s->font_small);
    }
}
static void calculate_result(ShellState *s) {
    const char *p = s->calculator;
    double values[64]; char ops[64]; int n = 0, opn = 0;
    int expect_value = 1;
    while (*p && n < 60) {
        if (isspace((unsigned char)*p)) { ++p; continue; }
        if (expect_value) {
            char *end = NULL; double v;
            if (*p == '(') { ++p; continue; }
            v = strtod(p, &end);
            if (end == p) return;
            values[n++] = v; p = end; expect_value = 0;
        } else {
            char op = *p++;
            if (op != '+' && op != '-' && op != '*' && op != '/') return;
            if (opn >= 60) return;
            ops[opn++] = op; expect_value = 1;
        }
    }
    if (n == 0 || expect_value || opn != n - 1) return;
    {
        int i = 0;
        while (i < opn) {
            if (ops[i] == '*' || ops[i] == '/') {
                if (ops[i] == '/' && values[i + 1] == 0.0) {
                    (void)snprintf(s->calculator, sizeof(s->calculator), "Cannot divide by zero"); return;
                }
                values[i] = ops[i] == '*' ? values[i] * values[i + 1] : values[i] / values[i + 1];
                memmove(&values[i + 1], &values[i + 2], (size_t)(n - i - 2) * sizeof(values[0]));
                memmove(&ops[i], &ops[i + 1], (size_t)(opn - i - 1) * sizeof(ops[0]));
                --n; --opn;
            } else ++i;
        }
    }
    {
        double result = values[0]; int i;
        for (i = 0; i < opn; ++i) result = ops[i] == '+' ? result + values[i + 1] : result - values[i + 1];
        (void)snprintf(s->calculator, sizeof(s->calculator), "%.10g", result);
    }
}

static void append_editor(ShellState *s, const char *text) {
    size_t n = strlen(text);
    if (s->editor_length + n >= EDITOR_CAPACITY - 1) return;
    memcpy(s->editor_text + s->editor_length, text, n + 1);
    s->editor_length += n;
}
static void save_editor(ShellState *s) {
    FILE *f = fopen("alphex-note.txt", "w");
    if (f != NULL) { (void)fwrite(s->editor_text, 1, s->editor_length, f); fclose(f); }
}

static void handle_text(ShellState *s, const char *text) {
    size_t n = strlen(text);
    if (s->input_focus == 1 && s->show_start) {
        if (strlen(s->search) + n < sizeof(s->search) - 1) strcat(s->search, text);
    } else if (s->input_focus == 2) {
        if (s->terminal_input_length + n < sizeof(s->terminal_input) - 1) {
            strcat(s->terminal_input, text); s->terminal_input_length += n;
        }
    } else if (s->input_focus == 3) append_editor(s, text);
    else if (s->input_focus == 4) {
        if (strlen(s->browser_url) + n < sizeof(s->browser_url) - 1) strcat(s->browser_url, text);
    } else if (s->input_focus == 5) {
        if (strlen(s->calculator) + n < sizeof(s->calculator) - 1) strcat(s->calculator, text);
    }
}

static void handle_key(ShellState *s, SDL_KeyboardEvent *key) {
    SDL_Keycode code = key->keysym.sym;
    SDL_Keymod mod = (SDL_Keymod)key->keysym.mod;
    if ((mod & KMOD_CTRL) && code == SDLK_SPACE) {
        s->show_start = !s->show_start; s->show_quick = 0; s->input_focus = s->show_start ? 1 : 0; return;
    }
    if ((mod & KMOD_GUI) && code == SDLK_SPACE) { s->show_start = !s->show_start; s->input_focus = s->show_start ? 1 : 0; return; }
    if ((mod & KMOD_ALT) && code == SDLK_F4) { close_active(s); return; }
    if (code == SDLK_ESCAPE) {
        if (s->show_start || s->show_quick || s->show_notifications || s->show_power) {
            s->show_start = s->show_quick = s->show_notifications = s->show_power = 0; s->input_focus = 0;
        } else if (s->active_window >= 0) close_active(s);
        return;
    }
    if (s->input_focus == 1 && s->show_start) {
        if (code == SDLK_BACKSPACE) { size_t n = strlen(s->search); if (n) s->search[n - 1] = '\0'; }
        else if (code == SDLK_RETURN || code == SDLK_KP_ENTER) {
            int i; for (i = 0; i < APP_COUNT; ++i) if (strstr(app_name((AppId)i), s->search) != NULL) { open_app(s, (AppId)i); break; }
        }
    } else if (s->input_focus == 2) {
        if (code == SDLK_BACKSPACE && s->terminal_input_length > 0) s->terminal_input[--s->terminal_input_length] = '\0';
        else if (code == SDLK_RETURN || code == SDLK_KP_ENTER) execute_terminal(s);
        else if ((mod & KMOD_CTRL) && code == SDLK_c) { s->terminal_input[0] = '\0'; s->terminal_input_length = 0; }
    } else if (s->input_focus == 3) {
        if (code == SDLK_BACKSPACE && s->editor_length > 0) s->editor_text[--s->editor_length] = '\0';
        else if (code == SDLK_RETURN || code == SDLK_KP_ENTER) append_editor(s, "\n");
        else if ((mod & KMOD_CTRL) && code == SDLK_s) save_editor(s);
    } else if (s->input_focus == 4) {
        if (code == SDLK_BACKSPACE) { size_t n = strlen(s->browser_url); if (n) s->browser_url[n - 1] = '\0'; }
        else if (code == SDLK_RETURN || code == SDLK_KP_ENTER) {
            if (s->browser_url[0] && strstr(s->browser_url, "://") == NULL) {
                char temp[256]; (void)snprintf(temp, sizeof(temp), "https://%s", s->browser_url);
                (void)snprintf(s->browser_url, sizeof(s->browser_url), "%s", temp);
            }
            if (s->browser_url[0]) (void)SDL_OpenURL(s->browser_url);
        }
    } else if (s->input_focus == 5) {
        if (code == SDLK_BACKSPACE) { size_t n = strlen(s->calculator); if (n) s->calculator[n - 1] = '\0'; }
        else if (code == SDLK_RETURN || code == SDLK_KP_ENTER) calculate_result(s);
        else if (code == SDLK_c) s->calculator[0] = '\0';
    }
}

static void handle_app_click(ShellState *s, AppWindow *w, int x, int y) {
    SDL_Rect c = {w->rect.x + 1, w->rect.y + 48, w->rect.w - 2, w->rect.h - 49};
    int i;
    if (w->app == APP_TERMINAL) { s->input_focus = 2; return; }
    if (w->app == APP_EDITOR) {
        if (y >= c.y + c.h - 48 && x >= c.x + c.w - 160) save_editor(s);
        else s->input_focus = 3;
    } else if (w->app == APP_SETTINGS) {
        SDL_Rect right = {c.x + 270, c.y + 16, c.w - 292, c.h - 32};
        if (point_in((SDL_Rect){right.x + 16, right.y + 73, 126, 48}, x, y)) s->dark_theme = !s->dark_theme;
        else if (point_in((SDL_Rect){right.x + 154, right.y + 73, 126, 48}, x, y)) s->wallpaper = (s->wallpaper + 1) % 3;
    } else if (w->app == APP_CALCULATOR) {
        const char *keys[] = {"7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "C", "0", ".", "+"};
        for (i = 0; i < 16; ++i) {
            int row = i / 4, col = i % 4;
            SDL_Rect r = {c.x + 24 + col * ((c.w - 64) / 4), c.y + 106 + row * 56, (c.w - 76) / 4, 44};
            if (point_in(r, x, y)) {
                if (i == 12) s->calculator[0] = '\0';
                else if (strlen(s->calculator) + 2 < sizeof(s->calculator)) strcat(s->calculator, keys[i]);
                return;
            }
        }
        s->input_focus = 5;
    } else if (w->app == APP_BROWSER) {
        if (y < c.y + 65) s->input_focus = 4;
        else if (y < c.y + 310) {
            if (x < c.x + c.w / 2) (void)snprintf(s->browser_url, sizeof(s->browser_url), "https://openai.com");
            else (void)snprintf(s->browser_url, sizeof(s->browser_url), "https://nepsenx.pages.dev");
            (void)SDL_OpenURL(s->browser_url);
        }
    } else if (w->app == APP_STORE) {
        for (i = 0; i < APP_COUNT; ++i) {
            int col = i % 3, row = i / 3;
            SDL_Rect r = {c.x + 20 + col * ((c.w - 58) / 3), c.y + 48 + row * 76, (c.w - 78) / 3, 64};
            if (point_in(r, x, y)) { s->installed[i] = 1; open_app(s, (AppId)i); return; }
        }
    } else if (w->app == APP_NETWORK) {
        if (y < c.y + 125) s->wifi_enabled = !s->wifi_enabled;
        else s->bluetooth_enabled = !s->bluetooth_enabled;
    } else if (w->app == APP_FILES) {
        if (y >= c.y + 100 && y < c.y + 276) {
            int col = clamp_int((x - (c.x + 22)) / ((c.w - 60) / 4), 0, 3);
            int row = clamp_int((y - (c.y + 100)) / 88, 0, 1);
            const char *paths[] = {"Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "System", "Recycle Bin"};
            (void)snprintf(s->file_path, sizeof(s->file_path), "%s", paths[row * 4 + col]);
        }
    }
}

static int find_window_at(ShellState *s, int x, int y) {
    int i;
    if (s->active_window >= 0 && s->active_window < MAX_WINDOWS &&
        s->windows[s->active_window].open && !s->windows[s->active_window].minimized &&
        point_in(s->windows[s->active_window].rect, x, y)) return s->active_window;
    for (i = MAX_WINDOWS - 1; i >= 0; --i)
        if (i != s->active_window && s->windows[i].open && !s->windows[i].minimized &&
            point_in(s->windows[i].rect, x, y)) return i;
    return -1;
}

static void handle_mouse_down(ShellState *s, int x, int y, Uint8 button, Uint8 clicks) {
    int i;
    const int dock_w = 440;
    const int dock_x = (s->width - dock_w) / 2;
    const int dock_y = s->height - TASKBAR_HEIGHT + 6;
    SDL_Rect applications = {8, 4, 122, 26};
    SDL_Rect places = {136, 4, 62, 26};
    SDL_Rect system = {204, 4, 68, 26};
    SDL_Rect top = {0, 0, s->width, TOP_PANEL_HEIGHT};
    SDL_Rect dock = {dock_x, dock_y, dock_w, 52};

    if (button != SDL_BUTTON_LEFT) return;

    if (s->show_start) {
        SDL_Rect p = {12, TOP_PANEL_HEIGHT + 8, 560, 492};
        if (p.y + p.h > s->height - TASKBAR_HEIGHT - 8)
            p.h = s->height - TASKBAR_HEIGHT - p.y - 8;
        if (point_in(applications, x, y)) {
            s->show_start = 0;
            s->input_focus = 0;
            return;
        }
        if (point_in((SDL_Rect){p.x + 18, p.y + 78, p.w - 36, 38}, x, y)) {
            s->input_focus = 1;
            return;
        }
        if (point_in(p, x, y)) {
            if (y >= p.y + 448 && x >= p.x + p.w - 112) {
                s->show_start = 0; s->show_power = 1; return;
            }
            if (y >= p.y + 132 && y < p.y + 154 && x >= p.x + p.w - 156) {
                open_app(s, APP_STORE); return;
            }
            if (y >= p.y + 158 && y < p.y + 342) {
                int col = clamp_int((x - (p.x + 22)) / 130, 0, 3);
                int row = clamp_int((y - (p.y + 158)) / 92, 0, 1);
                AppId app = (AppId[]){APP_FILES, APP_TERMINAL, APP_BROWSER, APP_SETTINGS,
                                      APP_EDITOR, APP_MONITOR, APP_CALCULATOR, APP_STORE}[row * 4 + col];
                open_app(s, app);
                return;
            }
            return;
        }
        s->show_start = 0;
        s->input_focus = 0;
    }

    if (s->show_quick) {
        SDL_Rect p = {s->width - 326, TOP_PANEL_HEIGHT + 8, 304, 334};
        if (point_in((SDL_Rect){p.x + 20, p.y + 62, 124, 64}, x, y)) s->wifi_enabled = !s->wifi_enabled;
        else if (point_in((SDL_Rect){p.x + 158, p.y + 62, 124, 64}, x, y)) s->bluetooth_enabled = !s->bluetooth_enabled;
        else if (point_in((SDL_Rect){p.x + 22, p.y + 162, 260, 28}, x, y)) s->brightness = s->brightness >= 90 ? 30 : s->brightness + 20;
        else if (point_in((SDL_Rect){p.x + 22, p.y + 216, 260, 28}, x, y)) s->volume = s->volume >= 90 ? 25 : s->volume + 20;
        else if (point_in((SDL_Rect){p.x + 22, p.y + 260, 260, 38}, x, y)) s->night_light = !s->night_light;
        else if (!point_in(p, x, y)) s->show_quick = 0;
        return;
    }

    if (s->show_notifications) s->show_notifications = 0;

    if (point_in(top, x, y)) {
        if (point_in(applications, x, y)) {
            s->show_start = !s->show_start;
            s->show_quick = 0;
            s->input_focus = s->show_start ? 1 : 0;
            return;
        }
        if (point_in(places, x, y)) { open_app(s, APP_FILES); return; }
        if (point_in(system, x, y)) { open_app(s, APP_SETTINGS); return; }
        if (x >= s->width - 136) { s->show_notifications = 1; return; }
        if (x >= s->width - 230) { s->show_quick = !s->show_quick; return; }
        return;
    }

    if (point_in(dock, x, y)) {
        AppId pinned[] = {APP_FILES, APP_TERMINAL, APP_BROWSER, APP_SETTINGS,
                          APP_EDITOR, APP_MONITOR, APP_COMODEL, APP_STORE};
        int index = (x - (dock_x + 10)) / 52;
        if (index >= 0 && index < 8 && x >= dock_x + 8 && x < dock_x + dock_w - 8)
            open_app(s, pinned[index]);
        return;
    }

    if (s->show_power) {
        SDL_Rect p = {s->width - 258, s->height - TASKBAR_HEIGHT - 166, 236, 148};
        if (point_in((SDL_Rect){p.x + 18, p.y + 108, p.w - 36, 26}, x, y)) s->running = 0;
        s->show_power = 0;
        return;
    }

    if (y >= 62 && y < 482 && x < 112) {
        int row = (y - 62) / 84;
        AppId icons[] = {APP_FILES, APP_BROWSER, APP_TERMINAL, APP_COMODEL, APP_TRASH};
        if (row >= 0 && row < 5) {
            if (clicks >= 2) open_app(s, icons[row]);
            return;
        }
    }

    i = find_window_at(s, x, y);
    if (i >= 0) {
        AppWindow *w = &s->windows[i];
        int rel_x = x - w->rect.x;
        move_window_to_front(s, i);
        if (y < w->rect.y + 48) {
            if (rel_x >= w->rect.w - 48) { close_active(s); return; }
            if (rel_x >= w->rect.w - 84) {
                if (w->maximized) { w->rect = w->restore_rect; w->maximized = 0; }
                else {
                    w->restore_rect = w->rect;
                    w->rect = (SDL_Rect){12, TOP_PANEL_HEIGHT + 8, s->width - 24,
                                         s->height - TASKBAR_HEIGHT - TOP_PANEL_HEIGHT - 16};
                    w->maximized = 1;
                }
                return;
            }
            if (rel_x >= w->rect.w - 120) { w->minimized = 1; s->active_window = -1; return; }
            w->dragging = 1;
            w->restore_rect.x = x - w->rect.x;
            w->restore_rect.y = y - w->rect.y;
            return;
        }
        if (x >= w->rect.x + w->rect.w - 22 && y >= w->rect.y + w->rect.h - 22) {
            w->resizing = 1;
            w->restore_rect.x = x;
            w->restore_rect.y = y;
            return;
        }
        handle_app_click(s, w, x, y);
        return;
    }
    s->input_focus = 0;
}
static void handle_event(ShellState *s, SDL_Event *event) {
    if (event->type == SDL_QUIT) s->running = 0;
    else if (event->type == SDL_KEYDOWN) handle_key(s, &event->key);
    else if (event->type == SDL_TEXTINPUT) handle_text(s, event->text.text);
    else if (event->type == SDL_MOUSEBUTTONDOWN)
        handle_mouse_down(s, event->button.x, event->button.y, event->button.button, event->button.clicks);
    else if (event->type == SDL_MOUSEBUTTONUP) {
        int i; for (i = 0; i < MAX_WINDOWS; ++i) { s->windows[i].dragging = 0; s->windows[i].resizing = 0; }
    } else if (event->type == SDL_MOUSEMOTION) {
        int i;
        for (i = 0; i < MAX_WINDOWS; ++i) {
            AppWindow *w = &s->windows[i];
            if (w->dragging) {
                w->rect.x = event->motion.x - w->restore_rect.x; w->rect.y = event->motion.y - w->restore_rect.y;
                w->rect.x = clamp_int(w->rect.x, 0, s->width - w->rect.w);
                w->rect.y = clamp_int(w->rect.y, 0, s->height - TASKBAR_HEIGHT - 48);
            } else if (w->resizing) {
                w->rect.w = clamp_int(event->motion.x - w->rect.x, WINDOW_MIN_WIDTH, s->width - w->rect.x);
                w->rect.h = clamp_int(event->motion.y - w->rect.y, WINDOW_MIN_HEIGHT, s->height - TASKBAR_HEIGHT - w->rect.y);
            }
        }
    } else if (event->type == SDL_WINDOWEVENT && event->window.event == SDL_WINDOWEVENT_SIZE_CHANGED) {
        s->width = event->window.data1; s->height = event->window.data2;
    }
}

int alphex_shell_self_test(void) {
    SDL_Surface *surface = NULL; SDL_Renderer *renderer = NULL; ShellState s; int result = 1;
    memset(&s, 0, sizeof(s));
    if (SDL_Init(SDL_INIT_TIMER) != 0) return 1;
    if (TTF_Init() != 0) { SDL_Quit(); return 1; }
    surface = SDL_CreateRGBSurfaceWithFormat(0, 1280, 720, 32, SDL_PIXELFORMAT_ARGB8888);
    if (surface == NULL) goto cleanup;
    renderer = SDL_CreateSoftwareRenderer(surface);
    if (renderer == NULL) goto cleanup;
    s.renderer = renderer; s.width = 1280; s.height = 720; s.dark_theme = 1;
    if (!load_fonts(&s)) goto cleanup;
    draw_desktop(&s, 0.5f);
    puts("ALPHEX_DESKTOP_SHELL_SELF_TEST=PASS");
    puts("desktop_shell=2D_WINDOWED_SDL");
    puts("built_in_apps=14");
    puts("window_controls=drag,minimize,maximize,close,resize");
    result = 0;
cleanup:
    if (s.font) TTF_CloseFont(s.font);
    if (s.font_small) TTF_CloseFont(s.font_small);
    if (s.font_bold) TTF_CloseFont(s.font_bold);
    if (renderer) SDL_DestroyRenderer(renderer);
    if (surface) SDL_FreeSurface(surface);
    TTF_Quit(); SDL_Quit(); return result;
}

int alphex_shell_run(void) {
    ShellState s; SDL_Event event; Uint64 frequency, frame_ticks, last_fps; int result = 1;
    memset(&s, 0, sizeof(s));
    s.running = 1; s.dark_theme = 0; s.wifi_enabled = 1; s.bluetooth_enabled = 0;
    s.volume = 65; s.brightness = 80; s.active_window = -1; s.wallpaper = 0;
    s.browser_url[0] = '\0'; (void)snprintf(s.file_path, sizeof(s.file_path), "Home");
    for (int i = 0; i < APP_COUNT; ++i) s.installed[i] = 1;
    if (SDL_Init(SDL_INIT_VIDEO | SDL_INIT_TIMER) != 0) {
        fprintf(stderr, "SDL desktop initialization failed: %s\n", SDL_GetError()); return 1;
    }
    if (TTF_Init() != 0) {
        fprintf(stderr, "SDL_ttf initialization failed: %s\n", TTF_GetError()); SDL_Quit(); return 1;
    }
    if (!load_fonts(&s)) {
        fprintf(stderr, "Alphex UI fonts not found. Install fonts-dejavu-core.\n");
        TTF_Quit(); SDL_Quit(); return 1;
    }
    SDL_SetHint(SDL_HINT_RENDER_SCALE_QUALITY, "1");
    s.window = SDL_CreateWindow(SHELL_TITLE, SDL_WINDOWPOS_CENTERED, SDL_WINDOWPOS_CENTERED,
                                1280, 720, SDL_WINDOW_RESIZABLE | SDL_WINDOW_ALLOW_HIGHDPI);
    if (s.window == NULL) { fprintf(stderr, "Window creation failed: %s\n", SDL_GetError()); goto cleanup; }
    s.renderer = SDL_CreateRenderer(s.window, -1, SDL_RENDERER_SOFTWARE);
    if (s.renderer == NULL) { fprintf(stderr, "CPU renderer creation failed: %s\n", SDL_GetError()); goto cleanup; }
    SDL_SetRenderDrawBlendMode(s.renderer, SDL_BLENDMODE_BLEND);
    SDL_StartTextInput();
    frequency = SDL_GetPerformanceFrequency(); if (frequency == 0) frequency = 1;
    frame_ticks = frequency / 60U; if (frame_ticks == 0) frame_ticks = 1;
    last_fps = SDL_GetPerformanceCounter(); s.fps_time = last_fps;
    while (s.running) {
        Uint64 start = SDL_GetPerformanceCounter(), now;
        int w, h; float elapsed;
        while (SDL_PollEvent(&event)) handle_event(&s, &event);
        if (!s.running) break;
        now = SDL_GetPerformanceCounter(); elapsed = (float)((double)now / (double)frequency);
        SDL_GetWindowSize(s.window, &w, &h); if (w > 0 && h > 0) { s.width = w; s.height = h; }
        draw_desktop(&s, elapsed); SDL_RenderPresent(s.renderer);
        ++s.frame_count;
        if (now - last_fps >= frequency) { s.fps = s.frame_count; s.frame_count = 0; last_fps = now; }
        if (now - start < frame_ticks) {
            Uint64 remaining = frame_ticks - (now - start);
            Uint32 ms = (Uint32)((remaining * 1000ULL) / frequency);
            if (ms > 1U) SDL_Delay(ms - 1U);
            while (SDL_GetPerformanceCounter() - start < frame_ticks) SDL_Delay(0);
        }
    }
    result = 0;
cleanup:
    SDL_StopTextInput();
    if (s.renderer) SDL_DestroyRenderer(s.renderer);
    if (s.window) SDL_DestroyWindow(s.window);
    if (s.font) TTF_CloseFont(s.font);
    if (s.font_small) TTF_CloseFont(s.font_small);
    if (s.font_bold) TTF_CloseFont(s.font_bold);
    TTF_Quit(); SDL_Quit(); return result;
}
