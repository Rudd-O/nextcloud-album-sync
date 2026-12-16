package com.ruddo.nextcloudalbumsync;

/**
 * Bridge between the Java picker layer and the Rust cdylib: the static
 * native method below is implemented by
 * `Java_com_ruddo_nextcloudalbumsync_NativePicker_onTreePicked` in
 * src/ui.rs (convention-based JNI — no registration needed).
 */
public final class NativePicker {
    private NativePicker() {}

    /** Called by {@link PickerActivity} with the picked tree URI. */
    public static native void onTreePicked(String uri);
}