package eu.depau.nemu;

import android.transition.ChangeBounds;
import android.transition.Fade;
import android.transition.TransitionManager;
import android.transition.TransitionSet;
import android.view.View;
import android.view.ViewGroup;
import android.view.animation.LinearInterpolator;
import android.view.animation.PathInterpolator;

/** Material's curves and times. Android's "Remove animations" needs no code: everything here follows
 *  the system's animation scale, and at 0 it jumps to the end. */
final class Motion {
    static final PathInterpolator STANDARD = new PathInterpolator(0.2f, 0, 0, 1);
    /** Emphasized: for what comes in, and for what leaves. */
    static final PathInterpolator DECELERATE = new PathInterpolator(0.05f, 0.7f, 0.1f, 1);
    static final PathInterpolator ACCELERATE = new PathInterpolator(0.3f, 0, 0.8f, 0.15f);

    /** Let what the caller changes next in `parent` grow, shrink and fade to its new place. */
    static void change(ViewGroup parent) {
        TransitionManager.beginDelayedTransition(parent, new TransitionSet()
            .addTransition(new ChangeBounds()).addTransition(new Fade())
            .setDuration(250).setInterpolator(STANDARD));
    }

    /** A sign on the phone's display comes, or goes and is removed. */
    static void sign(View v, boolean comes) {
        if (comes) v.setAlpha(0);
        v.animate().alpha(comes ? 1 : 0).setDuration(150).setInterpolator(new LinearInterpolator())
            .withEndAction(comes ? null : () -> ((ViewGroup) v.getParent()).removeView(v));
    }

    private Motion() {}
}
