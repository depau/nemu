package eu.depau.nemu;

import android.app.AlertDialog;
import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Typeface;
import android.os.Handler;
import android.os.Looper;
import android.text.SpannableString;
import android.text.TextUtils;
import android.text.format.DateFormat;
import android.text.format.DateUtils;
import android.text.style.ForegroundColorSpan;
import android.view.View;
import android.widget.ImageView;
import android.widget.TextView;

import java.util.Date;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.function.Consumer;
import java.util.function.Supplier;

/** Small things that several places need. */
final class Ui {
    private static final ExecutorService WORKER = Executors.newSingleThreadExecutor();
    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    static int dp(Context c, float n) {
        return Math.round(n * c.getResources().getDisplayMetrics().density);
    }

    static Typeface regular(Context c) { return c.getResources().getFont(R.font.fira_sans_regular); }
    static Typeface medium(Context c) { return c.getResources().getFont(R.font.fira_sans_medium); }

    static void show(View v, boolean visible) {
        v.setVisibility(visible ? View.VISIBLE : View.GONE);
    }

    /** Setting the same text again would lay out the whole screen. */
    static void text(TextView v, CharSequence text) {
        if (!TextUtils.equals(v.getText(), text)) v.setText(text);
    }

    /** Fill a row of layout/status. Icon 0 is the spinner. */
    static void status(View row, int icon, int color, CharSequence text) {
        ImageView image = row.findViewById(R.id.status_icon);
        show(image, icon != 0);
        show(row.findViewById(R.id.status_busy), icon == 0);
        if (icon != 0) {
            image.setImageResource(icon);
            image.setImageTintList(ColorStateList.valueOf(row.getContext().getColor(color)));
        }
        text(row.findViewById(R.id.status_text), text);
    }

    /** The sign and the word for what the phone is doing. */
    static void condition(View row, Phone.State state) {
        switch (state) {
            case RUNNING: status(row, R.drawable.ic_dot, R.color.primary, "Running"); break;
            case SLEEPING: status(row, R.drawable.ic_moon, R.color.on_surface_variant, "Sleeping"); break;
            case PAUSED: status(row, R.drawable.ic_pause, R.color.on_surface_variant, "Paused"); break;
            case STARTING: status(row, 0, 0, "Starting\u2026"); break;
            case SAVING: status(row, 0, 0, "Saving\u2026"); break;
            case OFF: status(row, R.drawable.ic_power, R.color.on_surface_variant, "Off"); break;
            case CRASHED: status(row, R.drawable.ic_error, R.color.error, "Crashed"); break;
        }
        ((TextView) row.findViewById(R.id.status_text)).setTypeface(medium(row.getContext()));
    }

    /** Two lines, the first one in its own colour. */
    static CharSequence lines(Context c, int color, String first, String second) {
        return parts(c, color, first, "\n" + second);
    }

    /** The first part in its own colour, the second one dim. */
    static CharSequence parts(Context c, int color, String first, String second) {
        SpannableString s = new SpannableString(first + second);
        s.setSpan(new ForegroundColorSpan(c.getColor(color)), 0, first.length(), 0);
        s.setSpan(new ForegroundColorSpan(c.getColor(R.color.on_surface_variant)), first.length(), s.length(), 0);
        return s;
    }

    /** "12 min ago"; after a day the date. */
    static String ago(Context c, long time) {
        long minutes = (System.currentTimeMillis() - time) / 60_000;
        if (minutes < 1) return "just now";
        if (minutes < 60) return minutes + " min ago";
        if (minutes < 24 * 60) return minutes / 60 + " h ago";
        return "on " + DateFormat.getMediumDateFormat(c).format(new Date(time));
    }

    /** What a crash costs. A clock time, because an age would go on growing. */
    static String lost(Context c, Phone phone) {
        long saved = phone.savedAt();
        if (saved == 0) return phone.storage.ownFirmware()
            ? "It starts again empty." : "It starts again as it came with the app.";
        String time = DateFormat.getTimeFormat(c).format(new Date(saved));
        return "Everything since " + time + (DateUtils.isToday(saved) ? " today"
            : " on " + DateFormat.getMediumDateFormat(c).format(new Date(saved))) + " is lost.";
    }

    /** A question with Cancel and `verb`. `warn` is for an answer that deletes something. */
    static void ask(Context c, String title, String message, String verb, boolean warn, Runnable yes) {
        AlertDialog d = show(new AlertDialog.Builder(c).setTitle(title).setMessage(message)
            .setNegativeButton("Cancel", null).setPositiveButton(verb, (dialog, which) -> yes.run()));
        if (warn) d.getButton(AlertDialog.BUTTON_POSITIVE).setTextColor(c.getColor(R.color.error));
    }

    /** Android's own style of the message wins over the theme, so it is set here. */
    static AlertDialog show(AlertDialog.Builder b) {
        AlertDialog d = b.show();
        TextView message = d.findViewById(android.R.id.message);
        if (message != null) {
            message.setTextAppearance(R.style.Text_Dim);
            message.setTypeface(regular(d.getContext()));
            message.setLineHeight(Math.round(20 * message.getResources().getDisplayMetrics().scaledDensity));
        }
        return d;
    }

    /** `work` off the UI thread, one after the other, then `done` with its result on the UI thread. */
    static <T> void later(Supplier<T> work, Consumer<T> done) {
        WORKER.execute(() -> {
            T result = work.get();
            MAIN.post(() -> done.accept(result));
        });
    }

    private Ui() {}
}
