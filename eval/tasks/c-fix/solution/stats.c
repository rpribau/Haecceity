#include "stats.h"

int max_of(const int *xs, int n) {
    int m = xs[0];
    for (int i = 1; i < n; i++) {
        if (xs[i] > m) {
            m = xs[i];
        }
    }
    return m;
}

double mean_of(const int *xs, int n) {
    int sum = 0;
    for (int i = 0; i < n; i++) {
        sum += xs[i];
    }
    return (double)sum / n;
}
