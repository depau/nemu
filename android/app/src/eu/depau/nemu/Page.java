package eu.depau.nemu;

import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.TextView;

/** A page beside the running phone: a bar with a title and an arrow back, and its content. */
abstract class Page {
    final MainActivity activity;
    final Phone phone;
    /** With the bar. */
    final View view;

    Page(MainActivity a, ViewGroup parent, String title, int layout) {
        activity = a;
        phone = Phone.get(a);
        view = LayoutInflater.from(a).inflate(R.layout.page, parent, false);
        title(title);
        view.findViewById(R.id.back).setOnClickListener(v -> a.onBackPressed());
        Ui.show(view.findViewById(R.id.action), false);
        LayoutInflater.from(a).inflate(layout, view.findViewById(R.id.content), true);
    }

    final <T extends View> T find(int id) { return view.findViewById(id); }

    final void title(String title) { Ui.text(find(R.id.title), title); }

    /** The icon at the end of the bar. */
    final void action(int icon, String label, Runnable run) {
        ImageView v = find(R.id.action);
        v.setImageResource(icon);
        v.setContentDescription(label);
        v.setOnClickListener(x -> run.run());
        Ui.show(v, true);
    }

    /** The phone has changed; also once in a while. */
    void update() {}

    /** A phone has another skin. */
    void skinChanged() {}

    /** Skins were added, replaced or removed. */
    void skinsChanged() {}

    /** Firmware files were chosen; what was wrong with them, or "". */
    void firmwareChanged(String problems) {}

    final void problem(String text) {
        View problem = find(R.id.problem);
        Ui.show(problem, !text.isEmpty());
        Ui.status(problem, R.drawable.ic_error, R.color.error, text);
    }
}
