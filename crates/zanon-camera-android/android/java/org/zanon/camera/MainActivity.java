package org.zanon.camera;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import java.util.ArrayDeque;
import java.util.ArrayList;

/**
 * The only Java in the app. Android hands these events to an Activity class and nowhere else, so
 * they are queued here for the Rust side (see incoming() in jni_util.rs).
 */
public final class MainActivity extends NativeActivity {
    private static final int PICK = 1;
    /** What happened ("received", "picked" or "back"), followed by content URIs. */
    private final ArrayDeque<String[]> events = new ArrayDeque<>();

    @Override
    protected void onCreate(Bundle state) {
        // A share is handled once, not again when the app is restored or reopened from recents.
        boolean old = (getIntent().getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0;
        if (state == null && !old) received(getIntent());
        super.onCreate(state);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        received(intent);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == PICK && result == RESULT_OK && data != null) add("picked", data);
    }

    @Override
    public void onBackPressed() {
        push(new String[] {"back"});
    }

    public void pick() {
        Intent i = new Intent(Intent.ACTION_GET_CONTENT);
        i.addCategory(Intent.CATEGORY_OPENABLE).setType("image/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        startActivityForResult(i, PICK);
    }

    public String[] nextEvent() {
        synchronized (events) {
            return events.poll();
        }
    }

    private void push(String[] event) {
        synchronized (events) {
            events.add(event);
        }
    }

    private void received(Intent intent) {
        String action = intent.getAction();
        if (Intent.ACTION_SEND.equals(action) || Intent.ACTION_SEND_MULTIPLE.equals(action) || Intent.ACTION_EDIT.equals(action)) {
            // Pictures to edit are not passed on by themselves.
            add(Intent.ACTION_EDIT.equals(action) ? "picked" : "received", intent);
        }
    }

    private void add(String what, Intent intent) {
        ArrayList<Uri> uris = new ArrayList<>();
        try {
            ArrayList<Uri> many = null;
            if (Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction())) many = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            else if (Intent.ACTION_SEND.equals(intent.getAction())) uris.add((Uri) intent.getParcelableExtra(Intent.EXTRA_STREAM));
            if (many != null) uris.addAll(many);
        } catch (RuntimeException e) {
            // Broken extras from another app: fall through to the other places.
        }
        uris.remove(null);
        ClipData clip = intent.getClipData();
        if (uris.isEmpty() && clip != null) {
            for (int i = 0; i < clip.getItemCount(); i++) uris.add(clip.getItemAt(i).getUri());
        }
        if (uris.isEmpty()) uris.add(intent.getData());
        ArrayList<String> event = new ArrayList<>();
        event.add(what);
        for (Uri u : uris) {
            // Only content URIs: a file path could point at our own private files.
            if (u != null && "content".equals(u.getScheme())) event.add(u.toString());
        }
        if (event.size() > 1) push(event.toArray(new String[0]));
    }
}
