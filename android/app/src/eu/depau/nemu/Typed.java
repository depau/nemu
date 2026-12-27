package eu.depau.nemu;

import android.text.TextWatcher;

/** Only the end of a change matters. */
abstract class Typed implements TextWatcher {
    @Override public final void beforeTextChanged(CharSequence s, int start, int count, int after) {}
    @Override public final void onTextChanged(CharSequence s, int start, int before, int count) {}
}
