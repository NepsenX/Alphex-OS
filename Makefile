CC ?= cc
PKG_CONFIG ?= pkg-config
BUILD_DIR ?= build
CPPFLAGS += -Icore/include -Iengine -Idesktop/src
CFLAGS ?= -O2 -std=c11 -Wall -Wextra -Werror -pedantic
# SDL shell has bounded UI strings and optional helper code; keep the rest of the project strict.
SHELL_CFLAGS = -Wno-unused-function -Wno-format-truncation
SDL_CFLAGS := $(shell $(PKG_CONFIG) --cflags sdl2)
SDL_LIBS := $(shell $(PKG_CONFIG) --libs sdl2)
SDL_TTF_CFLAGS := $(shell $(PKG_CONFIG) --cflags SDL2_ttf)
SDL_TTF_LIBS := $(shell $(PKG_CONFIG) --libs SDL2_ttf)
COMMON_RENDER = core/src/point_projector.c engine/co_model_scene.c
.PHONY: all test clean release
all: $(BUILD_DIR)/alphex-desktop $(BUILD_DIR)/alphex-server
$(BUILD_DIR):
	mkdir -p $(BUILD_DIR)
$(BUILD_DIR)/alphex-desktop: desktop/src/main.c desktop/src/shell.c desktop/src/shell.h $(COMMON_RENDER) engine/co_model_scene.h core/include/alphex/point_projector.h core/include/alphex/limits.h | $(BUILD_DIR)
	$(CC) $(CPPFLAGS) $(CFLAGS) $(SHELL_CFLAGS) $(SDL_CFLAGS) $(SDL_TTF_CFLAGS) desktop/src/main.c desktop/src/shell.c $(COMMON_RENDER) -o $@ $(SDL_LIBS) $(SDL_TTF_LIBS) -lm
$(BUILD_DIR)/alphex-server: server/src/main.c core/include/alphex/limits.h | $(BUILD_DIR)
	$(CC) $(CPPFLAGS) $(CFLAGS) server/src/main.c -o $@
$(BUILD_DIR)/test-core: tests/test_core.c core/include/alphex/limits.h | $(BUILD_DIR)
	$(CC) $(CPPFLAGS) $(CFLAGS) tests/test_core.c -o $@
$(BUILD_DIR)/test-projection: tests/test_projection.c core/src/point_projector.c core/include/alphex/point_projector.h | $(BUILD_DIR)
	$(CC) $(CPPFLAGS) $(CFLAGS) tests/test_projection.c core/src/point_projector.c -o $@ -lm
test: all $(BUILD_DIR)/test-core $(BUILD_DIR)/test-projection
	$(BUILD_DIR)/test-core
	$(BUILD_DIR)/test-projection
	$(BUILD_DIR)/alphex-desktop --self-test
	$(BUILD_DIR)/alphex-desktop --shell-self-test
	$(BUILD_DIR)/alphex-server --self-test
release: all test
clean:
	rm -rf $(BUILD_DIR)
