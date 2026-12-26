package com.example.gfxbench;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Locale;

final class Stats {
    private final ArrayList<Long> values = new ArrayList<>();
    private long sum;
    private long min = Long.MAX_VALUE;
    private long max = Long.MIN_VALUE;

    synchronized void add(long ns) {
        values.add(ns);
        sum += ns;
        if (ns < min) min = ns;
        if (ns > max) max = ns;
    }

    synchronized void reset() {
        values.clear();
        sum = 0;
        min = Long.MAX_VALUE;
        max = Long.MIN_VALUE;
    }

    synchronized long count() {
        return values.size();
    }

    synchronized String summary(String unit) {
        int n = values.size();
        if (n == 0) return "n=0";
        ArrayList<Long> copy = new ArrayList<>(values);
        Collections.sort(copy);
        double scale = unit.equals("ms") ? 1e6 : 1.0;
        return String.format(Locale.US,
                "n=%d avg=%.3f%s min=%.3f%s p50=%.3f%s p90=%.3f%s p99=%.3f%s max=%.3f%s",
                n, sum / (double) n / scale, unit, min / scale, unit,
                copy.get((int) (n * 0.50)) / scale, unit,
                copy.get(Math.min(n - 1, (int) (n * 0.90))) / scale, unit,
                copy.get(Math.min(n - 1, (int) (n * 0.99))) / scale, unit,
                max / scale, unit);
    }
}
