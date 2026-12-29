#define _POSIX_C_SOURCE 200809L
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>
#include <time.h>
#include <unistd.h>

/* Bounded synthetic out-of-core streaming demonstration. */
#define MAX_DIM 2048u
#define MAX_LAYERS 256u
#define MAX_TILE_ROWS 128u
#define MAX_MODEL_BYTES ((size_t)256u * 1024u * 1024u)

static double now_sec(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0.0;
    return (double)ts.tv_sec + (double)ts.tv_nsec * 1e-9;
}

static int parse_size(const char *text, size_t *out) {
    char *end = NULL;
    unsigned long long value;
    if (!text || !*text || text[0] == '-' || !out) return -1;
    errno = 0;
    value = strtoull(text, &end, 10);
    if (errno == ERANGE || end == text || *end != 0 ||
        value > (unsigned long long)SIZE_MAX) return -1;
    *out = (size_t)value;
    return 0;
}

static int validate_parameters(size_t dim, size_t layers,
                               size_t tile_rows, size_t *model_bytes_out) {
    size_t matrix_items, total_items, model_bytes;
    if (dim == 0 || dim > MAX_DIM) return -1;
    if (layers == 0 || layers > MAX_LAYERS) return -1;
    if (tile_rows == 0 || tile_rows > MAX_TILE_ROWS || tile_rows > dim) return -1;
    if (dim > SIZE_MAX / dim) return -1;
    matrix_items = dim * dim;
    if (layers > SIZE_MAX / matrix_items) return -1;
    total_items = matrix_items * layers;
    if (total_items > SIZE_MAX / sizeof(float)) return -1;
    model_bytes = total_items * sizeof(float);
    if (model_bytes > MAX_MODEL_BYTES) return -1;
    if (model_bytes_out) *model_bytes_out = model_bytes;
    return 0;
}

static int create_dummy_model(FILE *fp, size_t dim, size_t num_layers) {
    float *row = (float *)malloc(dim * sizeof(float));
    if (!row) return -1;
    for (size_t layer = 0; layer < num_layers; ++layer) {
        for (size_t j = 0; j < dim; ++j)
            row[j] = (float)((layer + 1) * 0.001 + (double)(j % 7) * 0.0001);
        for (size_t i = 0; i < dim; ++i) {
            if (fwrite(row, sizeof(float), dim, fp) != dim) {
                free(row);
                return -1;
            }
        }
    }
    free(row);
    return 0;
}

static int streaming_forward(const char *path, size_t dim, size_t num_layers,
                             size_t tile_rows, float *out_first4,
                             double *elapsed_sec) {
    FILE *fp = fopen(path, "rb");
    float *x = NULL, *y = NULL, *tile = NULL;
    if (!fp) return -1;
    x = (float *)malloc(dim * sizeof(float));
    y = (float *)malloc(dim * sizeof(float));
    tile = (float *)malloc(tile_rows * dim * sizeof(float));
    if (!x || !y || !tile) goto fail;

    for (size_t j = 0; j < dim; ++j) x[j] = 1.0f / (float)dim;
    {
        double start = now_sec();
        for (size_t layer = 0; layer < num_layers; ++layer) {
            for (size_t r0 = 0; r0 < dim; r0 += tile_rows) {
                size_t rows = (r0 + tile_rows <= dim) ? tile_rows : (dim - r0);
                size_t count = rows * dim;
                if (fread(tile, sizeof(float), count, fp) != count) goto fail;
                for (size_t r = 0; r < rows; ++r) {
                    const float *weights = tile + r * dim;
                    float acc = 0.0f;
                    for (size_t j = 0; j < dim; ++j) acc += weights[j] * x[j];
                    y[r0 + r] = (acc > 0.0f) ? acc : 0.0f;
                }
            }
            {
                float *tmp = x;
                x = y;
                y = tmp;
            }
        }
        *elapsed_sec = now_sec() - start;
    }
    for (size_t i = 0; i < 4 && i < dim; ++i) out_first4[i] = x[i];
    free(x);
    free(y);
    free(tile);
    fclose(fp);
    return 0;

fail:
    free(x);
    free(y);
    free(tile);
    fclose(fp);
    return -1;
}

int main(int argc, char **argv) {
    size_t dim = 512, layers = 64, tile_rows = 16, model_bytes = 0;
    char model_path[] = "/tmp/alphex_model_c_XXXXXX";
    int model_fd;
    FILE *model_fp;
    float out4[4] = {0};
    double elapsed = 0.0;
    struct rusage ru;

    if (argc > 4) {
        fprintf(stderr, "Usage: %s [dim [layers [tile_rows]]]\n", argv[0]);
        return 2;
    }
    if ((argc > 1 && parse_size(argv[1], &dim) != 0) ||
        (argc > 2 && parse_size(argv[2], &layers) != 0) ||
        (argc > 3 && parse_size(argv[3], &tile_rows) != 0)) {
        fprintf(stderr, "Invalid numeric argument; use positive integers.\n");
        return 2;
    }
    if (validate_parameters(dim, layers, tile_rows, &model_bytes) != 0) {
        fprintf(stderr, "Out of bounds: dim<=%u, layers<=%u, tile_rows<=%u, file<=256 MiB.\n",
                MAX_DIM, MAX_LAYERS, MAX_TILE_ROWS);
        return 2;
    }

    model_fd = mkstemp(model_path);
    if (model_fd < 0) {
        perror("mkstemp");
        return 1;
    }
    model_fp = fdopen(model_fd, "wb");
    if (!model_fp) {
        perror("fdopen");
        close(model_fd);
        unlink(model_path);
        return 1;
    }
    if (create_dummy_model(model_fp, dim, layers) != 0) {
        fprintf(stderr, "Failed to create synthetic model file.\n");
        fclose(model_fp);
        unlink(model_path);
        return 1;
    }
    if (fclose(model_fp) != 0) {
        fprintf(stderr, "Failed to close synthetic model file.\n");
        unlink(model_path);
        return 1;
    }

    if (streaming_forward(model_path, dim, layers, tile_rows, out4, &elapsed) != 0) {
        fprintf(stderr, "Streaming failed; input file may be incomplete.\n");
        unlink(model_path);
        return 1;
    }
    unlink(model_path);

    printf("=== Alphex Out-of-Core Streaming Demo ===\n");
    printf("Status             : SYNTHETIC DEMONSTRATION\n");
    printf("Model file size    : %.2f MiB\n", (double)model_bytes / (1024.0 * 1024.0));
    printf("Dimensions         : %zu layers, %zux%zu float32\n", layers, dim, dim);
    printf("Streaming tile buf : %.2f KiB (%zu rows/read)\n",
           (double)(tile_rows * dim * sizeof(float)) / 1024.0, tile_rows);
    if (getrusage(RUSAGE_SELF, &ru) == 0) {
#ifdef __APPLE__
        printf("Process Peak RSS   : %.2f MiB\n", (double)ru.ru_maxrss / (1024.0 * 1024.0));
#else
        printf("Process Peak RSS   : %.2f MiB\n", (double)ru.ru_maxrss / 1024.0);
#endif
    } else {
        printf("Process Peak RSS   : unavailable\n");
    }
    printf("Elapsed time       : %.4f s\n", elapsed);
    printf("Output[0..3]       : [%.4e, %.4e, %.4e, %.4e]\n",
           out4[0], out4[1], out4[2], out4[3]);
    return 0;
}
