package eu.depau.nemu;

import android.graphics.RectF;
import android.view.View;

/** What shows the phone: a skin, or the large keys. */
interface Face {
    /** The view to redraw after a slice. */
    View view();

    /** Where the display is in {@link #view}, after its layout. */
    void lcd(RectF out);
}
