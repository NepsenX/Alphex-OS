#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>
#include <time.h>

/*
 * Alphex Out-of-Core Streaming Engine (Pure C, Zero-Dependency)
 *
 * Streams a multi-layer float32 matrix-vector workload directly from disk
 * using a fixed, tiny tile buffer so peak RAM stays well under 20 MiB
 * regardless of model size on disk.
 */

static double now_sec(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec + (double)ts.tv_nsec * 1e-9;
}

static int create_dummy_model(const char *path, size_t dim, size_t num_layers) {
    FILE *fp = fopen(path, "wb");
    if (!fp) return -1;

    float *row = (float *)malloc(dim * sizeof(float));
    if (!row) {
        fclose(fp);
        return -1;
    }

    for (size_t layer = 0; layer < num_layers; ++layer) {
        for (size_t j = 0; j < dim; ++j) {
            row[j] = (float)((layer + 1) * 0.001 + (double)(j % 7) * 0.0001);
        }
        for (size_t i = 0; i < dim; ++i) {
            if (fwrite(row, sizeof(float), dim, fp) != dim) {
                free(row);
                fclose(fp);
                return -1;
            }
        }
    }

    free(row);
    fclose(fp);
    return 0;
}

static int streaming_forward(
    const char *path,
    size_t dim,
    size_t num_layers,
    size_t tile_rows,
    float *out_first4,
    double *elapsed_sec
) {
    FILE *fp = fopen(path, "rb");
    if (!fp) return -1;

    float *x = (float *)malloc(dim * sizeof(float));
    float *y = (float *)malloc(dim * sizeof(float));
    float *tile = (float *)malloc(tile_rows * dim * sizeof(float));
    if (!x || !y || !tile) {
        free(x);
        free(y);
        free(tile);
        fclose(fp);
        return -1;
    }

    for (size_t j = 0; j < dim; ++j) {
        x[j] = 1.0f / (float)dim;
    }

    double t0 = now_sec();
    for (size_t layer = 0; layer < num_layers; ++layer) {
        for (size_t r0 = 0; r0 < dim; r0 += tile_rows) {
            size_t rows = (r0 + tile_rows <= dim) ? tile_rows : (dim - r0);
            size_t count = rows * dim;
            if (fread(tile, sizeof(float), count, fp) != count) {
                free(x);
                free(y);
                free(tile);
                fclose(fp);
                return -1;
            }
            for (size_t r = 0; r < rows; ++r) {
                const float *w = tile + r * dim;
                float acc = 0.0f;
                for (size_t j = 0; j < dim; ++j) {
                    acc += w[j] * x[j];
                }
                y[r0 + r] = (acc > 0.0f) ? acc : 0.0f;
            }
        }
        float *tmp = x;
        x = y;
        y = tmp;
    }
    *elapsed_sec = now_sec() - t0;

    for (size_t i = 0; i < 4 && i < dim; ++i) {
        out_first4[i] = x[i];
    }

    free(x);
    free(y);
    free(tile);
    fclose(fp);
    return 0;
}

int main(int argc, char **argv) {
    size_t dim = (argc > 1) ? (size_t)strtoull(argv[1], NULL, 10) : 512;
    size_t layers = (argc > 2) ? (size_t)strtoull(argv[2], NULL, 10) : 64;
    size_t tile_rows = (argc > 3) ? (size_t)strtoull(argv[3], NULL, 10) : 16;

    const char *model_path = "/tmp/alphex_model_c.bin";
    if (create_dummy_model(model_path, dim, layers) != 0) {
        fprintf(stderr, "Failed to create dummy model file.\n");
        return 1;
    }

    float out4[4] = {0};
    double elapsed = 0.0;
    if (streaming_forward(model_path, dim, layers, tile_rows, out4, &elapsed) != 0) {
        fprintf(stderr, "Streaming forward pass failed.\n");
        remove(model_path);
        return 1;
    }
    remove(model_path);

    struct rusage ru;
    getrusage(RUSAGE_SELF, &ru);
    double model_mib = (double)(layers * dim * dim * sizeof(float)) / (1024.0 * 1024.0);
    double tile_kib = (double)(tile_rows * dim * sizeof(float)) / 1024.0;
    double peak_rss_mib = (double)ru.ru_maxrss / 1024.0;

    printf("=== Alphex Out-of-Core Streaming Engine (C) ===\n");
    printf("Model size on disk : %.2f MiB (%zu layers, %zux%zu float32)\n", model_mib, layers, dim, dim);
    printf("Streaming tile buf : %.2f KiB (%zu rows/read)\n", tile_kib, tile_rows);
    printf("Process Peak RSS   : %.2f MiB\n", peak_rss_mib);
    printf("Elapsed time       : %.4f s\n", elapsed);
    printf("Output[0..3]       : [%.4e, %.4e, %.4e, %.4e]\n", out4[0], out4[1], out4[2], out4[3]);
    return 0;
}
