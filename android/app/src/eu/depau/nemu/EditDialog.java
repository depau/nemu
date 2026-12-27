package eu.depau.nemu;

import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.os.Build;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.util.Locale;
import java.util.function.Consumer;
import java.util.function.Function;

/** A dialog with one or two text fields: the name of a phone, or one of its identifiers. */
final class EditDialog {
    private final Context context;
    private final AlertDialog.Builder builder;
    private final LinearLayout content;
    private final EditText[] fields;
    private AlertDialog dialog;

    private EditDialog(Context c, String title, String verb, String... values) {
        View view = LayoutInflater.from(c).inflate(R.layout.edit_dialog, null);
        context = c;
        content = view.findViewById(R.id.fields);
        fields = new EditText[values.length];
        builder = new AlertDialog.Builder(c).setTitle(title).setView(view)
            .setNegativeButton("Cancel", null).setPositiveButton(verb, null);
        for (int i = 0; i < values.length; i++) {
            View field = LayoutInflater.from(c).inflate(R.layout.field, content, false);
            fields[i] = field.findViewById(R.id.text);
            fields[i].setText(values[i]);
            field.findViewById(R.id.label).setBackgroundResource(R.color.surface_container_high);
            content.addView(field);
        }
    }

    private void label(int field, String label) {
        ((TextView) ((View) fields[field].getParent()).findViewById(R.id.label)).setText(label);
        fields[field].setContentDescription(label);
    }

    /** A sign at the end of each field. */
    private void copies() {
        for (EditText text : fields) {
            View copy = ((View) text.getParent()).findViewById(R.id.copy);
            text.setPaddingRelative(text.getPaddingStart(), 0, Ui.dp(context, 56), 0);
            Ui.show(copy, true);
            copy.setOnClickListener(v -> {
                context.getSystemService(ClipboardManager.class)
                    .setPrimaryClip(ClipData.newPlainText("", text.getText().toString()));
                // Android 13 says it itself.
                if (Build.VERSION.SDK_INT < 33) Toast.makeText(context, "Copied", Toast.LENGTH_SHORT).show();
            });
        }
    }

    private TextView line(int style) {
        TextView v = new TextView(context, null, 0, style);
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        p.topMargin = Ui.dp(context, 8);
        content.addView(v, p);
        return v;
    }

    /** A line that warns, with what `about` says of the fields; hidden for "". */
    private Runnable warning(Function<String[], String> about) {
        View row = LayoutInflater.from(context).inflate(R.layout.status, content, false);
        row.setPadding(0, Ui.dp(context, 8), 0, 0);
        row.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        content.addView(row);
        return () -> {
            String text = about.apply(texts());
            Ui.show(row, !text.isEmpty());
            Ui.status(row, R.drawable.ic_warning, R.color.warning, text);
            ((TextView) row.findViewById(R.id.status_text)).setTextColor(context.getColor(R.color.warning));
        };
    }

    private String[] texts() {
        String[] texts = new String[fields.length];
        for (int i = 0; i < fields.length; i++) texts[i] = fields[i].getText().toString();
        return texts;
    }

    /** `typed` runs after every change, `complete` says whether the button works. */
    private void show(Runnable typed, Function<String[], Boolean> complete, Consumer<String[]> done, Runnable random) {
        if (random != null) builder.setNeutralButton("Random", null);
        dialog = Ui.show(builder);
        dialog.getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        View save = dialog.getButton(AlertDialog.BUTTON_POSITIVE);
        save.setOnClickListener(v -> {
            dialog.dismiss();
            done.accept(texts());
        });
        // Set here, or it would close the dialog.
        if (random != null) dialog.getButton(AlertDialog.BUTTON_NEUTRAL).setOnClickListener(v -> random.run());
        Typed watcher = new Typed() {
            @Override public void afterTextChanged(Editable e) {
                typed.run();
                save.setEnabled(complete.apply(texts()));
            }
        };
        for (EditText f : fields) {
            f.addTextChangedListener(watcher);
            f.setSelection(f.length());
        }
        watcher.afterTextChanged(null);
    }

    // ---- What there is to edit ----

    /** `message` stands below the field, or is null. */
    static void name(Context c, String title, String verb, String name, String message, Consumer<String> done) {
        EditDialog d = new EditDialog(c, title, verb, name);
        d.label(0, "Name");
        d.fields[0].setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
        if (message != null) d.line(R.style.Text_Dim).setText(message);
        d.show(() -> {}, texts -> !texts[0].trim().isEmpty(), texts -> done.accept(texts[0].trim()), null);
    }

    /** Only what fits into an IMEI, at most `most` of it. */
    private static InputFilter hex(int most) {
        return (source, start, end, dest, from, to) -> {
            String kept = source.subSequence(start, end).toString().toUpperCase(Locale.ROOT).replaceAll("[^0-9A-F]", "");
            int room = most - (dest.length() - (to - from));
            return kept.length() > room ? kept.substring(0, Math.max(0, room)) : kept;
        };
    }

    private static final String[][] TO_TRY = {
        {"999999999999999", "Phone restricted, then Contact service, then the phone switches off."},
        {"00440000ABCDEFA", "Starts. *#06# shows signs instead of the letters."},
        {"0044", "Starts. *#06# shows question marks for the rest."},
        {"000000000000000", "Starts. *#06# shows zeros."}};

    static void imei(Context c, Device device, Runnable changed) {
        EditDialog d = new EditDialog(c, "IMEI", "Save", device.imei);
        EditText field = d.fields[0];
        d.label(0, "IMEI");
        d.copies();
        field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        field.setFilters(new InputFilter[] {hex(15)});
        Runnable warning = d.warning(texts -> {
            int odd = Nemu.oddities(texts[0], device.bluetooth);
            String text = (odd & Nemu.IMEI_LOCKS) != 0 ? "The phone locks itself and switches off with this IMEI."
                : (odd & Nemu.IMEI_ODD) != 0 ? "Not a regular IMEI. The phone starts anyway." : "";
            return texts[0].length() < 15 ? (text + " The rest is filled up with F.").trim() : text;
        });
        TextView open = d.line(R.style.Row);
        open.setText("Values to try");
        LinearLayout values = new LinearLayout(c);
        values.setOrientation(LinearLayout.VERTICAL);
        for (String[] value : TO_TRY) {
            TextView row = new TextView(c, null, 0, R.style.Row);
            row.setText(Ui.lines(c, R.color.on_surface, value[0], value[1]));
            row.setTextAppearance(R.style.Text);
            row.setPadding(0, Ui.dp(c, 8), 0, Ui.dp(c, 8));
            row.setOnClickListener(v -> {
                field.setText(value[0]);
                field.setSelection(field.length());
            });
            values.addView(row);
        }
        d.content.addView(values);
        open.setPadding(0, 0, 0, 0);
        Ui.show(values, false);
        open.setCompoundDrawablesRelativeWithIntrinsicBounds(0, 0, R.drawable.ic_expand, 0);
        if (Build.VERSION.SDK_INT >= 30) open.setStateDescription("Collapsed");
        open.setOnClickListener(v -> {
            boolean show = values.getVisibility() != View.VISIBLE;
            Ui.show(values, show);
            open.setCompoundDrawablesRelativeWithIntrinsicBounds(0, 0, show ? R.drawable.ic_collapse : R.drawable.ic_expand, 0);
            if (Build.VERSION.SDK_INT >= 30) open.setStateDescription(show ? "Expanded" : "Collapsed");
        });
        d.show(warning, texts -> true, texts -> {
            device.imei = texts[0];
            changed.run();
        }, () -> field.setText(Nemu.newIdentity().split("\n")[0]));
    }

    static void bluetooth(Context c, Device device, Runnable changed) {
        EditDialog d = new EditDialog(c, "Bluetooth address", "Save", device.bluetooth);
        EditText field = d.fields[0];
        d.label(0, "Bluetooth address");
        d.copies();
        field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        Runnable warning = d.warning(texts -> {
            if (texts[0].length() < 17) return "";
            String odd = (Nemu.oddities(device.imei, texts[0]) & Nemu.BLUETOOTH_ODD) != 0
                ? "Not a regular Bluetooth address. " : "";
            return (odd + (texts[0].equals(device.bluetooth) ? "" : "Bluetooth pairings are lost.")).trim();
        });
        d.show(() -> {
            pairs(field);
            warning.run();
        }, texts -> texts[0].length() == 17, texts -> {
            device.bluetooth = texts[0];
            changed.run();
        }, () -> field.setText(Nemu.newIdentity().split("\n")[1]));
    }

    /** Colons between the pairs, wherever something was typed, pasted or deleted. */
    private static void pairs(EditText field) {
        String text = field.getText().toString(), before = text.substring(0, Math.max(0, field.getSelectionStart()));
        String digits = digits(text);
        if (digits.length() > 12) digits = digits.substring(0, 12);
        String neat = digits.replaceAll("(..)(?=.)", "$1:");
        if (neat.equals(text)) return;
        int place = Math.min(digits(before).length(), digits.length());
        field.setText(neat);
        field.setSelection(Math.min(neat.length(), place + Math.max(0, place - 1) / 2));
    }

    private static String digits(String text) {
        return text.toUpperCase(Locale.ROOT).replaceAll("[^0-9A-F]", "");
    }

    static void serial(Context c, Device device, Runnable changed) {
        EditDialog d = new EditDialog(c, "Serial number", "Save", device.serial, device.longSerial);
        d.label(0, "Short");
        d.label(1, "Long");
        d.copies();
        for (EditText f : d.fields) f.setInputType(InputType.TYPE_CLASS_TEXT
            | InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        Runnable warning = d.warning(texts -> texts[0].length() != 9 ? refused(9) : texts[1].length() != 15 ? refused(15) : "");
        d.show(warning, texts -> true, texts -> {
            device.serial = texts[0];
            device.longSerial = texts[1];
            changed.run();
        }, () -> {
            String[] parts = Nemu.newIdentity().split("\n");
            d.fields[0].setText(parts[2]);
            d.fields[1].setText(parts[3]);
        });
    }

    private static String refused(int length) {
        return "The phone only takes " + length + " characters and keeps its old number.";
    }
}
