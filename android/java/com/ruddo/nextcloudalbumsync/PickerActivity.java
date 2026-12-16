package com.ruddo.nextcloudalbumsync;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

/**
 * Transparent helper activity: runs the system Storage Access Framework
 * folder picker (ACTION_OPEN_DOCUMENT_TREE), takes the persistable
 * read/write grant for the picked tree, records it ({@link Safer#setTree})
 * and wakes the Rust side ({@link NativePicker#onTreePicked}, a JNI
 * callback into the cdylib). It has no UI of its own and finishes at once.
 */
public class PickerActivity extends Activity {
    private static final int REQUEST_PICK_TREE = 42;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        if (savedInstanceState == null) {
            startActivityForResult(
                    new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE),
                    REQUEST_PICK_TREE);
        } else {
            // Process death / recreation mid-pick: give up — the app keeps
            // its previous pick, and picking again is one tap away.
            finish();
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQUEST_PICK_TREE && resultCode == RESULT_OK && data != null) {
            Uri uri = data.getData();
            if (uri != null) {
                try {
                    getContentResolver().takePersistableUriPermission(uri,
                            Intent.FLAG_GRANT_READ_URI_PERMISSION
                                    | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
                } catch (SecurityException ignored) {
                    // The picker did not offer a persistable grant; the
                    // session grant still works until the process dies.
                }
                Safer.init(this);
                Safer.setTree(uri.toString());
                NativePicker.onTreePicked(uri.toString());
            }
        }
        finish();
    }
}